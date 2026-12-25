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
        self.send_spi_command_with_timeout(&[0x80, 0x01], 20)
            .await?; //set chip in STDBY_XOSC mode
        self.send_spi_command_with_timeout(&[0x9d, 0x01], 20)
            .await?; // set DIO2 as rf sw
        self.send_spi_command_with_timeout(&[0x8A, 0x00], 20)
            .await?; //set sx1262 to GFSK mode
        self.send_spi_command_with_timeout(&[0x98, 0xD7, 0xDB], 20)
            .await?; // CalibrateImage 863–870 MHz
        self.send_spi_command_with_timeout(&[0x86, 0x36, 0x40, 0x00, 0x00], 20)
            .await?; // set frequency to 868MHz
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
