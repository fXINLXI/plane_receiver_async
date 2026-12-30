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
    pub async fn config(&mut self) -> Result<(), RadioError> {
        self.rst.set_low(); //reset the chip
        Timer::after_millis(1).await;
        self.rst.set_high();
        Timer::after_millis(3).await;
        self.cs.set_high();

        with_timeout(Duration::from_millis(10), self.busy.wait_for_low())
            .await
            .map_err(|_| RadioError::Timeout)?;

        self.send_spi_command_with_timeout(&[0x97, 0x02, 0x00, 0x01, 0x40], 20)
            .await?; // apply 1.8V to TCXO
        self.send_spi_command_with_timeout(&[0x89, 0x7F], 80)
            .await?; // calibrate

        let commands: &[&[u8]] = &[
            &[0x80, 0x01],                                           // set chip in STDBY_XOSC mode
            &[0x9d, 0x01],                                           // set DIO2 as rf sw
            &[0x8A, 0x00],                                           // set sx1262 to GFSK mode
            &[0x98, 0xD7, 0xDB],                                     // CalibrateImage 863–870 MHz
            &[0x86, 0x36, 0x58, 0x66, 0x66],                         // set frequency to 869.525MHz
            &[0x8B, 0x00, 0x37, 0x8E, 0x09, 0x1A, 0x00, 0x93, 0x75], // set bitrate to 72kbps,freq_dev to 36kHz, RxBw to 156,2kHz
            &[0x8C, 0x00, 0x20, 0x05, 0x20, 0x01, 0x00, 0x08, 0x02, 0x01], //set preamble_det to 15b, preamble_len to 32b, sync_word_len to 32b, data_len to 8b, CRC 2b, whitening ON, address filtering
            &[0x93, 0x30],                   // after Tx/Rx go to STDBY_XOSC mode
            &[0x95, 0x03, 0x05, 0x00, 0x01], // set PA to +20 dBm
            &[0x8E, 0x16, 0x04], // set power to +22 dBm (pa gives +20) and ramp time to 200us
            &[0x8F, 0x00, 0x00], // set Rx and Tx base address to 0x00
            &[0x08, 0x02, 0x43, 0x02, 0x43, 0x00, 0x00, 0x00, 0x00], // setup DIO1 IRQ to: Rx done, Tx done, CRC error, Timeout
        ];

        for command in commands {
            self.send_spi_command_with_timeout(command, 20).await?;
        }

        Ok(())
    }

    #[allow(dead_code)]
    async fn send_spi_command(&mut self, buffer: &[u8]) -> Result<(), embassy_rp::spi::Error> {
        self.busy.wait_for_low().await;
        self.cs.set_low();
        let result = self.spi.write(buffer).await;
        self.cs.set_high();
        result
    }

    #[allow(dead_code)]
    async fn send_spi_command_with_timeout(
        &mut self,
        buffer: &[u8],
        timeout: u64,
    ) -> Result<(), RadioError> {
        let result = with_timeout(
            Duration::from_millis(timeout),
            self.send_spi_command(buffer),
        )
        .await;
        Timer::after_nanos(700).await;

        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(RadioError::Spi(e)),
            Err(_) => {
                self.cs.set_high();
                Err(RadioError::Timeout)
            }
        }
    }
}
