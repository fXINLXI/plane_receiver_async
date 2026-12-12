#![no_std]
#![no_main]

use core::{fmt::Write, range::legacy};

use embassy_rp::i2c;
use embassy_rp::peripherals::I2C0;
use embassy_rp::usb::Driver;
use embassy_rp::{bind_interrupts, peripherals::USB};
use embassy_usb::class::cdc_acm::Receiver;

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

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let UsbController { mut tx, mut rx } = UsbController::init(&spawner, p.USB);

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
}

#[embassy_executor::task]
async fn blink(mut led: Output<'static>) {}
