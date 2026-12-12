#![no_std]
#![no_main]

use core::{fmt::Write, range::legacy};

use embassy_futures::select::{Either, select};
use embassy_rp::i2c::{self, I2c};
use embassy_rp::peripherals::I2C0;
use embassy_rp::usb::Driver;
use embassy_rp::{bind_interrupts, peripherals::USB};
use embassy_usb::class::cdc_acm::Receiver;
use embedded_hal_async::i2c::I2c as _;

use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_rp::gpio::{self, Output};
use embassy_time::{Duration, Timer};
use heapless::String;
use {defmt_rtt as _, panic_probe as _};

mod usb;
use usb::UsbController;

use embassy_sync::{blocking_mutex::raw::ThreadModeRawMutex, signal::Signal};

bind_interrupts!(struct Irqs {
    I2C0_IRQ => i2c::InterruptHandler<I2C0>;
});

static ERROR_SIGNAL: Signal<ThreadModeRawMutex, bool> = Signal::new();

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let UsbController { mut tx, mut rx } = UsbController::init(&spawner, p.USB);
    let mut i2c = I2c::new_async(p.I2C0, p.PIN_5, p.PIN_4, Irqs, i2c::Config::default());

    // let rx_fut = async {
    //     let mut buf = [0u8; 64];
    //     loop {
    //         rx.wait_connection().await;
    //         while let Ok(len) = rx.read_packet(&mut buf).await {
    //             let mut s: String<64> = String::new();

    //             let _ = write!(
    //                 s,
    //                 "odebrano {} bajtów : {}\r\n",
    //                 len,
    //                 core::str::from_utf8(&buf[..len]).unwrap(),
    //             );

    //             if tx.write_packet(s.as_bytes()).await.is_err() {
    //                 break;
    //             }
    //         }
    //     }
    // };
    let led = Output::new(p.PIN_23, gpio::Level::Low);
    spawner.spawn(error_blink(led).unwrap());

    ERROR_SIGNAL.signal(false);
}

#[embassy_executor::task] //ready
async fn error_blink(mut led: Output<'static>) {
    let mut should_blink = false;
    loop {
        if should_blink {
            match select(Timer::after_millis(100), ERROR_SIGNAL.wait()).await {
                Either::First(_) => led.toggle(),
                Either::Second(value) => should_blink = value,
            }
        } else {
            led.set_low();
            should_blink = ERROR_SIGNAL.wait().await;
        }
    }
}
