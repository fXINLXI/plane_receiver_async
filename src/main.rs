#![no_std]
#![no_main]

use core::time;

use embassy_rp::bind_interrupts;
use embassy_rp::spi::Config as SpiConfig;
use embassy_rp::spi::Spi;

use embassy_rp::i2c::{self, I2c};
use embassy_rp::peripherals::{I2C0, USB};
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
mod sd;
mod sx1262;
mod usb;

use embassy_sync::{blocking_mutex::raw::ThreadModeRawMutex, signal::Signal};

bind_interrupts!(struct Irqs {
    I2C0_IRQ => i2c::InterruptHandler<I2C0>;
});

static ERROR_SIGNAL: Signal<ThreadModeRawMutex, bool> = Signal::new();
static ABORT: Signal<ThreadModeRawMutex, bool> = Signal::new();
static USB_MESSAGES: Channel<ThreadModeRawMutex, String<32>, 2> = Channel::new();

pub const DEBUG_MODE: bool = false;

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let led = Output::new(p.PIN_25, gpio::Level::Low);
    spawner.spawn(error_blink(led).unwrap());

    let UsbController { tx, rx: _ } = UsbController::new(&spawner, p.USB);
    spawner.spawn(usb_send(tx).unwrap());

    Timer::after_millis(2000).await;

    //sx1262
    let mut spi1_cfg = SpiConfig::default();
    spi1_cfg.frequency = 1_000_000;
    let spi1 = Spi::new(
        p.SPI1, p.PIN_10, p.PIN_11, p.PIN_8, p.DMA_CH0, p.DMA_CH1, spi1_cfg,
    );
    let cs = Output::new(p.PIN_9, Level::High);
    let rst = Output::new(p.PIN_3, Level::High);
    let rf_sw = Output::new(p.PIN_2, Level::High);
    let busy = Input::new(p.PIN_0, gpio::Pull::Up);
    let int = Input::new(p.PIN_1, gpio::Pull::Up);
    let _cfg = SpiConfig::default();

    let mut radio = sx1262::Sx1262::new(spi1, cs, rst, rf_sw, busy, int);
    let _ = radio.config().await;

    //microSD
    let mut spi0_cfg = SpiConfig::default();
    spi0_cfg.frequency = 1_000_000;
    let spi0 = Spi::new(
        p.SPI0, p.PIN_6, p.PIN_7, p.PIN_4, p.DMA_CH2, p.DMA_CH3, spi0_cfg,
    );

    let sd_cs = Output::new(p.PIN_5, Level::High);
    let sd_det = Input::new(p.PIN_14, gpio::Pull::Up);

    let mut microSD = sd::Sd::new(spi0, sd_cs, sd_det);

    if let Err(e) = microSD.init().await {
        let _ = USB_MESSAGES.try_send(String::<32>::try_from("SD init error").unwrap());
        loop {
            Timer::after_millis(1000).await;
        }
    }
    Timer::after_millis(10).await;
    let _ = USB_MESSAGES.try_send(String::<32>::try_from("SD init finished").unwrap());

    Timer::after_millis(10).await;
    if let Err(e) = microSD.start_logging().await {
        ERROR_SIGNAL.signal(true);
    } else if let Err(e) = microSD.log(b"test").await {
        ERROR_SIGNAL.signal(true);
    } else {
        let _ = USB_MESSAGES.try_send(String::try_from("SD end log").unwrap());
    }

    let i2c = I2c::new_async(p.I2C0, p.PIN_13, p.PIN_12, Irqs, i2c::Config::default());
    let Ok(_mpu) = mpu6050::Mpu6050::new(i2c, 0x68).await else {
        return;
    };

    core::future::pending::<()>().await;
}

#[embassy_executor::task]
async fn error_blink(mut led: Output<'static>) {
    let mut should_blink = false;
    loop {
        if should_blink {
            led.toggle();
            Timer::after_millis(100).await;
            led.toggle();
            Timer::after_millis(100).await;
        } else {
            led.set_low();
            should_blink = ERROR_SIGNAL.wait().await;
        }

        if ERROR_SIGNAL.signaled() {
            should_blink = ERROR_SIGNAL.try_take().unwrap();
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
