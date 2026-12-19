use core::time::Duration;

use cortex_m::Peripherals;
use embassy_rp::{
    gpio::{Input, Output},
    peripherals::SPI1,
    spi::{self, Async, Spi},
    watchdog::ResetReason::TimedOut,
};
use embassy_time::Timer;

#[derive(Debug, defmt::Format)]
pub enum RadioError {
    Spi(spi::Error),
    BusyTimeout,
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

        self.send_spi_command(&[0x97, 0x02, 0x00, 0x01, 0x40])
            .await?; // apply 1.8V to TCXO
        self.send_spi_command(&[0x89, 0x7F]).await?; // calibrate
        self.send_spi_command(&[0x80, 0x01]).await?; //set chip in STDBY_XOSC mode
        self.send_spi_command(&[0x9d, 0x01]).await?; // set DIO2 as rf sw
        self.send_spi_command(&[0x8A, 0x00]).await?; //set lora to GFSK mode
        self.send_spi_command(&[0x98, 0xD7, 0xDB]).await?; // CalibrateImage 863–870 MHz
        self.send_spi_command(&[0x86, 0x36, 0x40, 0x00, 0x00])
            .await?; // set frequency to 868mHz
        Ok(())
    }

    pub async fn test(&mut self) {
        self.rf_sw.set_high();
        let _ = self.send_spi_command(&[0x95, 0x02, 0x02, 0x00, 0x01]).await;
        let _ = self.send_spi_command(&[0x8E, 0x0E, 0x04]).await;
        let _ = self.send_spi_command(&[0xD1]).await;

        let mut buf = [0x17, 0x00, 0x00, 0x00];
        self.cs.set_low();
        let _ = self.spi.transfer_in_place(&mut buf).await;
        self.cs.set_high();
    }

    async fn send_spi_command(&mut self, buffer: &[u8]) -> Result<(), RadioError> {
        self.busy.wait_for_low().await;
        self.cs.set_low();
        let result = self.spi.write(buffer).await;
        self.cs.set_high();
        Timer::after_nanos(700).await;
        result.map_err(RadioError::Spi)
    }
}
