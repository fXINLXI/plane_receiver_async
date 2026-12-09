#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_rp::gpio::{Level, Output};
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_probe as _};

#[embassy_executor::main]
async fn main(_spawner: Spawner) -> ! {
    let p = embassy_rp::init(Default::default());

    let mut led = Output::new(p.PIN_23, Level::Low);

    loop {
        led.toggle();

        Timer::after(Duration::from_millis(100)).await;
    }
}
