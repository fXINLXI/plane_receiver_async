#![no_std]
#![no_main]

use core::fmt::Write;
use core::time;

use embassy_rp::bind_interrupts;
use embassy_rp::pac::timer;
use embassy_rp::spi::Config as SpiConfig;
use embassy_rp::spi::Spi;

use embassy_rp::i2c::{self, I2c};
use embassy_rp::peripherals::{I2C0, USB};
use embassy_rp::usb::Driver;
use embassy_sync::channel::Channel;
use embassy_time::Duration;
use embassy_time::Instant;
use embassy_time::with_timeout;
use embassy_usb::class::cdc_acm::Sender;
use embassy_usb::msos::MinimumRecoveryTimeDescriptor;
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
static LOGS: Channel<ThreadModeRawMutex, String<64>, 3> = Channel::new();

pub const DEBUG_MODE: bool = true;

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let led = Output::new(p.PIN_25, gpio::Level::Low);
    spawner.spawn(error_blink(led).unwrap());

    let UsbController { tx, rx: _ } = UsbController::new(&spawner, p.USB);
    spawner.spawn(usb_send(tx).unwrap());

    Timer::after_millis(2000).await;

    //microSD
    let micro_sd = {
        let mut spi0_cfg = SpiConfig::default();
        spi0_cfg.frequency = 1_000_000;
        let spi0 = Spi::new(
            p.SPI0, p.PIN_6, p.PIN_7, p.PIN_4, p.DMA_CH2, p.DMA_CH3, spi0_cfg,
        );
        let sd_cs = Output::new(p.PIN_5, Level::High);
        let sd_det = Input::new(p.PIN_14, gpio::Pull::Up);
        sd::Sd::new(spi0, sd_cs, sd_det)
    };
    spawner.spawn(logger(micro_sd).unwrap());
    Timer::after_millis(200).await;

    //sx1262
    let mut radio = {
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
        sx1262::Sx1262::new(spi1, cs, rst, rf_sw, busy, int)
    };
    if radio.config(0x01).await.is_err() {
        ERROR_SIGNAL.signal(true);
        usb_msg("Sx1262 config failed").await;
        sd_log("Sx1262 config failed").await;
    } else {
        usb_msg("Sx1262 config succesfull").await;
        sd_log("Sx1262 config succesfull").await;
    }

    let i2c = I2c::new_async(p.I2C0, p.PIN_13, p.PIN_12, Irqs, i2c::Config::default());
    let Ok(_mpu) = mpu6050::Mpu6050::new(i2c, 0x68).await else {
        return;
    };

    let mut counter: i32 = 0;
    loop {
        let mut log: String<64> = String::new();
        write!(log, "{} ", counter).unwrap();

        sd_log(&log).await;
        counter = counter.wrapping_add(1);
        Timer::after_millis(1000).await;
    }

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

#[embassy_executor::task]
async fn logger(mut sd: sd::Sd) {
    let mut pending: Option<String<64>> = None;

    loop {
        loop {
            let mut result = sd.init().await;
            if result.is_ok() {
                result = sd.start_logging().await;
            }
            if result.is_err() {
                ERROR_SIGNAL.signal(true);
            }

            match result {
                Ok(()) => break,
                Err(sd::SdError::NoCard) => {
                    usb_msg("SD not detected").await;
                    sd.sd_det.wait_for_low().await;
                }
                Err(sd::SdError::WrongCardType) => {
                    usb_msg("wrong SD card").await;
                    sd.sd_det.wait_for_high().await;
                    sd.sd_det.wait_for_low().await;
                }
                Err(sd::SdError::Overflow) => {
                    usb_msg("SD overflow").await;
                    sd.sd_det.wait_for_high().await;
                }
                Err(sd::SdError::Timeout) => {
                    usb_msg("SD timeout").await;
                    Timer::after_millis(100).await;
                }
                Err(sd::SdError::Spi(e)) => {
                    usb_msg("SD spi error").await;
                    Timer::after_millis(100).await;
                    continue;
                }
                Err(sd::SdError::BadResponse(r)) => {
                    usb_msg("SD bad response").await;
                    Timer::after_millis(100).await;
                    continue;
                }
            }
        }

        ERROR_SIGNAL.signal(false);
        usb_msg("SD ready").await;

        loop {
            let msg = match pending.take() {
                Some(msg) => msg,
                None => LOGS.receive().await,
            };

            if sd.log(msg.as_bytes()).await.is_err() {
                pending = Some(String::try_from("logging error").unwrap());
                usb_msg("logging error").await;
                ERROR_SIGNAL.signal(true);
                break;
            } else if DEBUG_MODE {
                let mut log_info: String<64> = String::new();
                write!(log_info, "logged: {} ", msg).unwrap();
                usb_msg(&log_info).await;
            }
        }
    }
}

async fn usb_msg(text: &str) {
    if let Ok(msg) = String::try_from(text) {
        let _ = with_timeout(Duration::from_millis(500), USB_MESSAGES.send(msg)).await;
    }
}

async fn sd_log(text: &str) {
    if let Ok(msg) = String::try_from(text) {
        let _ = with_timeout(Duration::from_millis(500), LOGS.send(msg)).await;
    }
}
