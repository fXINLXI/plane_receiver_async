#![no_std]
#![no_main]

use embassy_futures::select::{Either, select};
use embassy_rp::pio::program::WaitSource::GPIO;
use embassy_rp::spi::Spi;
use embassy_rp::spi::{Async, Config as SpiConfig};
use embassy_rp::{bind_interrupts, dma};

use core::fmt::Write;
use embassy_rp::i2c::{self, I2c};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, I2C0, USB};
use embassy_rp::usb::Driver;
use embassy_sync::channel::Channel;
use embassy_usb::class::cdc_acm::Sender;
use heapless::String;

use crate::usb::UsbController;
use embassy_executor::Spawner;
use embassy_rp::gpio::{self, Input, Level, Output};
use embassy_time::Timer;

use {defmt_rtt as _, panic_probe as _};

mod mpu6050;
mod sx1262;
mod usb;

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

    let UsbController { tx, rx: _ } = UsbController::new(&spawner, p.USB);
    spawner.spawn(usb_send(tx).unwrap());

    Timer::after_millis(2000).await;

    let mut cfg = SpiConfig::default();
    cfg.frequency = 1_000_000;
    let spi = Spi::new(
        p.SPI1, p.PIN_10, p.PIN_11, p.PIN_8, p.DMA_CH0, p.DMA_CH1, cfg,
    );
    let mut cs = Output::new(p.PIN_9, Level::High);
    let mut rst = Output::new(p.PIN_3, Level::High);
    let mut rf_sw = Output::new(p.PIN_2, Level::High);
    let mut busy = Input::new(p.PIN_0, gpio::Pull::Up);
    let mut int = Input::new(p.PIN_1, gpio::Pull::Up);
    let mut cfg = SpiConfig::default();

    if let Ok(s) = String::<32>::try_from("test start") {
        let _ = USB_MESSAGES.try_send(s);
    }

    let mut radio = sx1262::Sx1262::new(spi, cs, rst, rf_sw, busy, int);
    let _ = radio.config().await;
    radio.test().await;

    if let Ok(s) = String::<32>::try_from("test stop") {
        let _ = USB_MESSAGES.try_send(s);
    }

    let i2c = I2c::new_async(p.I2C0, p.PIN_13, p.PIN_12, Irqs, i2c::Config::default());
    let Ok(mut mpu) = mpu6050::Mpu6050::new(i2c, 0x68).await else {
        return;
    };

    core::future::pending::<()>().await;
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
                break;
            }
            if tx.write_packet(b"\r\n").await.is_err() {
                break;
            }
        }
    }
}

//TODO: mpu deconstructor
