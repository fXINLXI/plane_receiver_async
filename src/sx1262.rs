use cortex_m::Peripherals;
use embassy_rp::{
    gpio::{Input, Output},
    peripherals::SPI1,
    spi::{self, Async, Spi},
    watchdog::ResetReason::TimedOut,
};
use embassy_time::{Duration, Timer, with_timeout};
use heapless::String;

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
    pub fn new(
        spi: Spi<'static, SPI1, Async>,
        cs: Output<'static>,
        rst: Output<'static>,
        rf_sw: Output<'static>,
        busy: Input<'static>,
        int: Input<'static>,
    ) -> Sx1262 {
        Sx1262 {
            spi,
            cs,
            rst,
            rf_sw,
            busy,
            int,
        }
    }

    pub async fn config(&mut self) -> Result<(), RadioError> {
        self.rst.set_low(); //reset the chip
        Timer::after_millis(1).await;
        self.rst.set_high();
        Timer::after_millis(10).await;

        self.send_spi_command_with_timeou(&[0x97, 0x02, 0x00, 0x01, 0x40], 20)
            .await?; // apply 1.8V to TCXOlet result = with_timeout(Duration::from_millis(10), i2c.write(addr, &[0x6B, 0x00])).await;
        self.send_spi_command_with_timeou(&[0x89, 0x7F], 20).await?; // calibrate
        self.send_spi_command_with_timeou(&[0x80, 0x01], 20).await?; //set chip in STDBY_XOSC mode
        self.send_spi_command_with_timeou(&[0x9d, 0x01], 20).await?; // set DIO2 as rf sw
        self.send_spi_command_with_timeou(&[0x8A, 0x00], 20).await?; //set lora to GFSK mode
        self.send_spi_command_with_timeou(&[0x98, 0xD7, 0xDB], 20)
            .await?; // CalibrateImage 863–870 MHz
        self.send_spi_command_with_timeou(&[0x86, 0x36, 0x40, 0x00, 0x00], 20)
            .await?; // set frequency to 868mHz
        Ok(())
    }

    pub async fn test(&mut self) {
        self.rf_sw.set_high();
        let _ = self
            .send_spi_command_with_timeou(&[0x95, 0x02, 0x02, 0x00, 0x01], 20)
            .await;
        let _ = self
            .send_spi_command_with_timeou(&[0x8E, 0x0E, 0x04], 20)
            .await;
        let _ = self.send_spi_command_with_timeou(&[0xD1], 20).await;

        let mut buf = [0x17, 0x00, 0x00, 0x00];
        self.cs.set_low();
        let _ = self.spi.transfer_in_place(&mut buf).await;
        self.cs.set_high();
    }

    async fn send_spi_command(&mut self, buffer: &[u8]) -> Result<(), embassy_rp::spi::Error> {
        self.busy.wait_for_low().await;
        self.cs.set_low();
        let result = self.spi.write(buffer).await;
        self.cs.set_high();
        result
    }

    async fn send_spi_command_with_timeou(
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
