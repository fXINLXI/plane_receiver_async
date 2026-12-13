#![no_std]
#![no_main]

use embassy_futures::select::{Either, select};
use embassy_rp::bind_interrupts;

use core::fmt::Write;
use embassy_rp::i2c::{self, I2c};
use embassy_rp::peripherals::{I2C0, USB};
use embassy_rp::usb::Driver;
use embassy_sync::channel::Channel;
use embassy_usb::class::cdc_acm::Sender;
use heapless::String;

use crate::usb::UsbController;
use embassy_executor::Spawner;
use embassy_rp::gpio::{self, Output};
use embassy_time::Timer;

use {defmt_rtt as _, panic_probe as _};

mod usb;

mod mpu6050;

use embassy_sync::{blocking_mutex::raw::ThreadModeRawMutex, signal::Signal};

bind_interrupts!(struct Irqs {
    I2C0_IRQ => i2c::InterruptHandler<I2C0>;
});

static ERROR_SIGNAL: Signal<ThreadModeRawMutex, bool> = Signal::new();
static ABORT: Signal<ThreadModeRawMutex, bool> = Signal::new();
static USB_MESSAGES: Channel<ThreadModeRawMutex, String<32>, 2> = Channel::new();

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let led = Output::new(p.PIN_23, gpio::Level::Low);
    spawner.spawn(error_blink(led).unwrap());

    let UsbController { tx, rx: _ } = UsbController::init(&spawner, p.USB);
    spawner.spawn(usb_send(tx).unwrap());

    let i2c = I2c::new_async(p.I2C0, p.PIN_13, p.PIN_12, Irqs, i2c::Config::default());
    let Ok(mut mpu) = mpu6050::Mpu6050::new(i2c, 0x68).await else {
        return;
    };

    loop {
        match mpu.gyro().await {
            Ok(acc) => {
                let mut msg: String<32> = String::new();
                if write!(msg, "{} {} {}", acc[0], acc[1], acc[2]).is_ok() {
                    USB_MESSAGES.send(msg).await;
                }
            }
            Err(_) => ERROR_SIGNAL.signal(true),
        }
        Timer::after_millis(100).await;
    }
}

#[embassy_executor::task]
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

#[embassy_executor::task]
async fn usb_send(mut tx: Sender<'static, Driver<'static, USB>>) {
    loop {
        tx.wait_connection().await;

        loop {
            let msg = USB_MESSAGES.receive().await;

            if tx.write_packet(msg.as_bytes()).await.is_err() {
                break; // rozłączono, czekaj od nowa
            }
            if tx.write_packet(b"\r\n").await.is_err() {
                break;
            }
        }
    }
}
