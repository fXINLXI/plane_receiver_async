use core::time;

use embassy_rp::{
    gpio::{Input, Output},
    peripherals::SPI1,
    spi::{self, Async, Spi},
};
use embassy_time::{Duration, Timer, with_timeout};

#[derive(Debug, defmt::Format)]
pub enum RadioError {
    Spi(spi::Error),
    Timeout,
}

pub struct Sx1262 {
    spi: Spi<'static, SPI1, Async>,
    cs: Output<'static>,
    rst: Output<'static>,
    rf_sw: Output<'static>,
    busy: Input<'static>,
    int: Input<'static>,
}

impl Sx1262 {
    #[allow(dead_code)]
    pub fn new(
        spi: Spi<'static, SPI1, Async>,
        mut cs: Output<'static>,
        rst: Output<'static>,
        rf_sw: Output<'static>,
        busy: Input<'static>,
        int: Input<'static>,
    ) -> Sx1262 {
        cs.set_high();
        Sx1262 {
            spi,
            cs,
            rst,
            rf_sw,
            busy,
            int,
        }
    }

    #[allow(dead_code)]
    pub fn deconstruct(
        self,
    ) -> (
        Spi<'static, SPI1, Async>,
        Output<'static>,
        Output<'static>,
        Output<'static>,
        Input<'static>,
        Input<'static>,
    ) {
        (self.spi, self.cs, self.rst, self.rf_sw, self.busy, self.int)
    }

    #[allow(dead_code)]
    pub async fn config(&mut self, addr: u8) -> Result<(), RadioError> {
        self.rst.set_low(); //reset the chip
        Timer::after_millis(1).await;
        self.rst.set_high();
        Timer::after_millis(3).await;

        with_timeout(Duration::from_millis(10), self.busy.wait_for_low())
            .await
            .map_err(|_| RadioError::Timeout)?;

        self.send_with_timeout(&[0x97, 0x02, 0x00, 0x01, 0x40], 20)
            .await?; // apply 1.8V to TCXO
        self.send_with_timeout(&[0x89, 0x7F], 80).await?; // calibrate

        let commands: &[&[u8]] = &[
            &[0x80, 0x01],                                           // set chip in STDBY_XOSC mode
            &[0x9d, 0x01],                                           // set DIO2 as rf sw
            &[0x8A, 0x00],                                           // set sx1262 to GFSK mode
            &[0x98, 0xD7, 0xDB],                                     // CalibrateImage 863–870 MHz
            &[0x86, 0x36, 0x58, 0x66, 0x66],                         // set frequency to 869.525MHz
            &[0x8B, 0x00, 0x37, 0x8E, 0x09, 0x1A, 0x00, 0x93, 0x75], // set bitrate to 72kbps,freq_dev to 36kHz, RxBw to 156,2kHz
            &[0x8C, 0x00, 0x20, 0x05, 0x20, 0x01, 0x00, 0x08, 0x02, 0x01], //set preamble_det to 16b, preamble_len to 32b, sync_word_len to 32b, data_len to 8b, CRC 2b, whitening ON, address filtering
            &[0x93, 0x30],                   // after Tx/Rx go to STDBY_XOSC mode
            &[0x95, 0x03, 0x05, 0x00, 0x01], // set PA to +20 dBm
            &[0x8E, 0x16, 0x04], // set power to +22 dBm (pa gives +20) and ramp time to 200us
            &[0x8F, 0x00, 0x00], // set Rx and Tx base address to 0x00
            &[0x08, 0x02, 0x43, 0x02, 0x43, 0x00, 0x00, 0x00, 0x00], // setup DIO1 IRQ to: Rx done, Tx done, CRC error, Timeout
        ];

        for command in commands {
            self.send_with_timeout(command, 20).await?;
        }

        let set_reg: &[&[u8; 3]] = &[
            &[0x06, 0xBC, 0xFF],
            &[0x06, 0xBD, 0xFF], // setup CRC initial value
            &[0x06, 0xBE, 0x80],
            &[0x06, 0xBF, 0x05], // setup CRC polynomial
            &[0x06, 0xCD, addr], // set node address to addr
            &[0x06, 0xC0, 0x93],
            &[0x06, 0xC1, 0x0B],
            &[0x06, 0xC2, 0x51],
            &[0x06, 0xC3, 0xDE], // setup sync word
            &[0x08, 0xAC, 0x96], // set rx gain to boosted
        ];

        for reg_and_val in set_reg {
            self.write_register(reg_and_val).await?;
        }

        let buf = &mut [0x1D, 0x08, 0xD8, 0x00, 0x00];
        self.transfer_with_timeout(buf, 20).await?;
        self.write_register(&[0x08, 0xD8, buf[4] | 0x1E]).await?; //TX clamp errata handeling

        Ok(())
    }

    ///////////////////////////////////////////////////////////////////////////////////////////////////

    #[allow(dead_code)]
    async fn transfer_with_timeout(
        &mut self,
        buf: &mut [u8],
        timeout: u64,
    ) -> Result<(), RadioError> {
        let result = match with_timeout(Duration::from_millis(timeout), self.transfer(buf)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(RadioError::Timeout),
        };

        self.cs.set_high();

        Timer::after_nanos(700).await;

        result
    }

    #[allow(dead_code)]
    async fn send_with_timeout(&mut self, data: &[u8], timeout: u64) -> Result<(), RadioError> {
        let result = match with_timeout(Duration::from_millis(timeout), self.send(data)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(RadioError::Timeout),
        };

        self.cs.set_high();

        Timer::after_nanos(700).await;

        result
    }

    ///////////////////////////////////////////////////////////////////////////////////////////////////

    #[allow(dead_code)]
    async fn transfer(&mut self, buf: &mut [u8]) -> Result<(), RadioError> {
        self.busy.wait_for_low().await;

        self.cs.set_low();

        match self.spi.transfer_in_place(buf).await {
            Ok(()) => Ok(()),
            Err(e) => Err(RadioError::Spi(e)),
        }?;
        Ok(())
    }

    #[allow(dead_code)]
    async fn send(&mut self, data: &[u8]) -> Result<(), RadioError> {
        self.busy.wait_for_low().await;

        self.cs.set_low();

        match self.spi.write(data).await {
            Ok(()) => Ok(()),
            Err(e) => Err(RadioError::Spi(e)),
        }?;
        Ok(())
    }

    async fn write_register(&mut self, reg_and_val: &[u8; 3]) -> Result<(), RadioError> {
        self.send_with_timeout(&[0x0D, reg_and_val[0], reg_and_val[1], reg_and_val[2]], 20)
            .await
    }
}
