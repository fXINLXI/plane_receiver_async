use embassy_rp::{
    gpio::{Input, Output},
    peripherals::SPI0,
    spi::{self, Async, Spi},
};
use embassy_time::{Duration, Instant, Timer, with_timeout};

use crate::sd::SdError::WrongCardType;

pub const BLOCK_SIZE: usize = 512;

#[derive(Debug, defmt::Format)]
pub enum SdError {
    Spi(spi::Error),
    Timeout,
    NoCard,
    BadResponse(u8),
    WrongCardType,
}
pub struct Sd {
    spi: Spi<'static, SPI0, Async>,
    cs: Output<'static>,
    pub sd_det: Input<'static>,
}

impl Sd {
    ///sd_det must be pullup
    #[allow(dead_code)]
    pub fn new(
        spi: Spi<'static, SPI0, Async>,
        mut cs: Output<'static>,
        sd_det: Input<'static>,
    ) -> Sd {
        cs.set_high();
        Sd { spi, cs, sd_det }
    }

    #[allow(dead_code)]
    pub fn deconstruct(self) -> (Spi<'static, SPI0, Async>, Output<'static>, Input<'static>) {
        (self.spi, self.cs, self.sd_det)
    }

    ///works only for sd v2 SDHC and SDXC, crc isn't supported, can write up to 2TB of data and then wraps, sd card usage can corrupt FAT32 file system
    #[allow(dead_code)]
    pub async fn init(&mut self) -> Result<(), SdError> {
        if self.sd_det.is_high() {
            return Err(SdError::NoCard);
        }

        self.spi.set_frequency(200000);

        // wait for sd card to get ready
        let _ = self.end().await;
        for _ in 1..10 {
            self.flush().await?;
        }

        self.reset().await?; //CMD0
        self.check_version().await?; //CMD8
        self.start_init().await?; //ACMD41
        self.check_addressing().await?; //CMD58

        self.spi.set_frequency(4_000_000);
        Ok(())
    }

    ///////////////////////////////////////////////////////////////////////////////////////////////////

    #[allow(dead_code)]
    async fn reset(&mut self) -> Result<(), SdError> {
        Timer::after_millis(20).await;
        let mut last = SdError::Timeout;
        for _ in 0..8 {
            match self.command_r1(0, 0, 0x95).await {
                Ok(0x01) => return Ok(()),
                Ok(r) => last = SdError::BadResponse(r),
                Err(e) => last = e,
            }
            Timer::after_millis(10).await;
        }
        Err(last)
    }

    ///checks if SD is v2
    #[allow(dead_code)]
    async fn check_version(&mut self) -> Result<(), SdError> {
        let r = self.command(8, 0x01AA, 0x87).await?;
        if r == 0x01 {
            let mut ocr: [u8; 4] = [0xFF; 4];
            self.transfer(&mut ocr).await?;
            let res = self.end().await;
            if ocr[2] != 0x01 || ocr[3] != 0xAA {
                return Err(SdError::BadResponse(ocr[3]));
            }
            if res.is_err() {
                return res;
            }
        } else {
            let _ = self.end().await;
            if r & 0x04 == 0x04 {
                return Err(SdError::WrongCardType); // r == 0x05 (illegal command) -> v1 card
            }
            return Err(SdError::BadResponse(r));
        };
        Ok(())
    }

    ///only works for SD v2
    #[allow(dead_code)]
    async fn start_init(&mut self) -> Result<(), SdError> {
        let start = Instant::now();
        loop {
            let r55 = self.command_r1(55, 0, 0x65).await?;
            if r55 & 0xFE != 0 {
                return Err(SdError::BadResponse(r55));
            }
            match self.command_r1(41, 0x4000_0000, 0x77).await? {
                0x00 => return Ok(()),
                0x01 => {}
                r => return Err(SdError::BadResponse(r)),
            }
            if start.elapsed() > Duration::from_millis(1000) {
                return Err(SdError::Timeout);
            }
            Timer::after_millis(10).await;
        }
    }

    ///check if SD supports block addressing (only SDHC and SDXC)
    #[allow(dead_code)]
    async fn check_addressing(&mut self) -> Result<(), SdError> {
        let r = self.command(58, 0, 0xFD).await?;
        if r != 0x00 {
            let _ = self.end().await;
            return Err(SdError::BadResponse(r));
        }
        let mut ocr = [0xFF; 4];
        let result = self.transfer(&mut ocr).await;
        let end = self.end().await;
        result?;
        end?;
        if ocr[0] & 0x80 == 0 {
            return Err(SdError::BadResponse(ocr[0]));
        }
        if ocr[0] & 0x40 != 0 {
            return Ok(());
        } else {
            return Err(WrongCardType);
        }
    }

    /// reads entire block of data and writes it to buf mutable reference
    #[allow(dead_code)]
    pub async fn read_block(
        &mut self,
        block: u32,
        buf: &mut [u8; BLOCK_SIZE],
    ) -> Result<(), SdError> {
        let r = self.command(17, block, 0xFF).await?;
        if r != 0x00 {
            let _ = self.end().await;
            return Err(SdError::BadResponse(r));
        }
        let res = self.read_data(buf).await;
        let end = self.end().await;
        res?;
        end?;
        Ok(())
    }

    /// writes entire block of data
    #[allow(dead_code)]
    pub async fn write_block(
        &mut self,
        block: u32,
        data: &[u8; BLOCK_SIZE],
    ) -> Result<(), SdError> {
        let r = self.command(24, block, 0xFF).await?;
        if r != 0x00 {
            let _ = self.end().await;
            return Err(SdError::BadResponse(r));
        }
        let res = self.write_data(data).await;
        let end = self.end().await;
        res?;
        end?;
        Ok(())
    }

    ///writes how many bytes you want to sd card after some offset
    #[allow(dead_code)]
    pub async fn write_bytes(&mut self, offset: u64, data: &[u8]) -> Result<(), SdError> {
        let mut pos = 0usize;
        let mut off = offset;
        while pos < data.len() {
            let block = (off / BLOCK_SIZE as u64) as u32;
            let in_block = (off % BLOCK_SIZE as u64) as usize;
            let n = core::cmp::min(BLOCK_SIZE - in_block, data.len() - pos);

            let mut buf = [0u8; BLOCK_SIZE];
            if n < BLOCK_SIZE {
                self.read_block(block, &mut buf).await?;
            }
            buf[in_block..in_block + n].copy_from_slice(&data[pos..pos + n]);
            self.write_block(block, &buf).await?;

            pos += n;
            off += n as u64;
        }
        Ok(())
    }

    ///reads how many bytes you want from sd card after some offset
    #[allow(dead_code)]
    pub async fn read_bytes(&mut self, offset: u64, out: &mut [u8]) -> Result<(), SdError> {
        let mut pos = 0usize;
        let mut off = offset;
        while pos < out.len() {
            let block = (off / BLOCK_SIZE as u64) as u32;
            let in_block = (off % BLOCK_SIZE as u64) as usize;
            let n = core::cmp::min(BLOCK_SIZE - in_block, out.len() - pos);

            let mut buf = [0u8; BLOCK_SIZE];
            self.read_block(block, &mut buf).await?;
            out[pos..pos + n].copy_from_slice(&buf[in_block..in_block + n]);

            pos += n;
            off += n as u64;
        }
        Ok(())
    }

    ///////////////////////////////////////////////////////////////////////////////////////////////////

    #[allow(dead_code)]
    async fn command_r1(&mut self, cmd: u8, arg: u32, crc: u8) -> Result<u8, SdError> {
        let result = self.command(cmd, arg, crc).await;
        let end = self.end().await;
        let r = result?;
        end?;
        Ok(r)
    }

    /// need to call end() after this function (cs remains low after this function)
    #[allow(dead_code)]
    async fn command(&mut self, cmd: u8, arg: u32, crc: u8) -> Result<u8, SdError> {
        self.start().await?;
        let a = arg.to_be_bytes();
        let mut frame = [0x40 | cmd, a[0], a[1], a[2], a[3], crc];
        if let Err(e) = self.transfer(&mut frame).await {
            return Err(e);
        }
        let result = self.wait_and_get_response_byte().await;
        result
    }

    #[allow(dead_code)]
    async fn wait_and_get_response_byte(&mut self) -> Result<u8, SdError> {
        for _ in 0..10 {
            let mut b = [0xFF];
            if let Err(e) = self.transfer(&mut b).await {
                return Err(e);
            }
            if b[0] & 0x80 == 0 {
                return Ok(b[0]);
            }
        }
        let _ = self.end().await;
        Err(SdError::Timeout)
    }

    #[allow(dead_code)]
    async fn read_data(&mut self, buf: &mut [u8; BLOCK_SIZE]) -> Result<(), SdError> {
        let start = Instant::now();
        loop {
            let mut b = [0xFF];
            self.transfer(&mut b).await?;
            match b[0] {
                0xFE => break,
                0xFF => {}
                e => return Err(SdError::BadResponse(e)),
            }
            if start.elapsed() > Duration::from_millis(200) {
                return Err(SdError::Timeout);
            }
        }
        buf.fill(0xFF);
        self.transfer(buf).await?;
        let mut crc = [0xFF; 2];
        self.transfer(&mut crc).await
    }

    #[allow(dead_code)]
    async fn write_data(&mut self, data: &[u8; BLOCK_SIZE]) -> Result<(), SdError> {
        self.send(&[0xFF, 0xFE]).await?;
        self.send(data).await?;
        self.send(&[0xFF, 0xFF]).await?;

        let mut resp = [0xFF];
        self.transfer(&mut resp).await?;
        if resp[0] & 0x1F != 0x05 {
            return Err(SdError::BadResponse(resp[0]));
        }

        let start = Instant::now();
        loop {
            let mut b = [0xFF];
            self.transfer(&mut b).await?;
            if b[0] == 0xFF {
                return Ok(());
            }
            if start.elapsed() > Duration::from_millis(260) {
                return Err(SdError::Timeout);
            }
        }
    }

    ///////////////////////////////////////////////////////////////////////////////////////////////////

    #[allow(dead_code)]
    async fn transfer(&mut self, buf: &mut [u8]) -> Result<(), SdError> {
        // 50ms timeout
        let result =
            match with_timeout(Duration::from_millis(50), self.spi.transfer_in_place(buf)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(SdError::Spi(e)),
                Err(_) => Err(SdError::Timeout),
            };

        if result.is_err() {
            self.cs.set_high();
        }
        result
    }

    #[allow(dead_code)]
    async fn send(&mut self, data: &[u8]) -> Result<(), SdError> {
        let result = match with_timeout(Duration::from_millis(50), self.spi.write(data)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(SdError::Spi(e)),
            Err(_) => Err(SdError::Timeout),
        };
        if result.is_err() {
            self.cs.set_high();
        }
        result
    }

    #[allow(dead_code)]
    async fn end(&mut self) -> Result<(), SdError> {
        self.cs.set_high();
        self.flush().await
    }

    #[allow(dead_code)]
    async fn start(&mut self) -> Result<(), SdError> {
        self.cs.set_low();
        self.flush().await
    }

    #[allow(dead_code)]
    async fn flush(&mut self) -> Result<(), SdError> {
        let mut buf: [u8; 1] = [0xff];
        self.transfer(&mut buf).await
    }
}
