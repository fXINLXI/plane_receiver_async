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

    pub async fn config(&mut self) {
        self.cs.set_low();

        self.cs.set_high();
    }

    pub async fn test(&mut self) -> Result<bool, RadioError> {
        Timer::after_millis(500).await;

        let mut buf = [0x1D, 0x07, 0x40, 0x00, 0x00, 0x00];

        self.cs.set_low();
        let wynik = self.spi.transfer_in_place(&mut buf).await;
        self.cs.set_high();
        wynik.map_err(RadioError::Spi)?;

        defmt::info!("odczyt: {=[u8]:x}", buf);

        Ok(buf[4] == 0x14 && buf[5] == 0x24)
    }
}

// bind_interrupts!(struct Irqs {
//     I2C0_IRQ => i2c::InterruptHandler<I2C0>;
//     DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>;
// });

// let mut cfg = SpiConfig::default();
// cfg.frequency = 1_000_000; // 1 MHz na początek

// let mut spi = Spi::new(
//     p.SPI0,
//     p.PIN_18,  // SCK
//     p.PIN_19,  // MOSI
//     p.PIN_16,  // MISO
//     p.DMA_CH0, // TX
//     p.DMA_CH1, // RX
//     cfg,
// );
// let mut cs = Output::new(p.PIN_17, Level::High); // CS ręcznie

// // jednoczesny zapis i odczyt
// let tx = [0x9F, 0x00, 0x00, 0x00]; // przykładowe dane
// let mut rx = [0u8; 4];

// cs.set_low();
// let wynik = spi.transfer(&mut rx, &tx).await;
// cs.set_high(); // także po błędzie

// if wynik.is_err() {
//     ERROR_SIGNAL.signal(true);
// }
