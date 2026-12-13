use embassy_rp::i2c::{self, Async, I2c};
use embassy_rp::peripherals::I2C0;
use embassy_time::{Duration, with_timeout};
use embedded_hal_async::i2c::I2c as _;
use heapless::String;

use crate::USB_MESSAGES;
use crate::{ABORT, ERROR_SIGNAL};

pub struct Mpu6050 {
    i2c: I2c<'static, I2C0, Async>,
    addr: u8,
}

#[derive(Debug, Clone, Copy, defmt::Format)]
pub enum MpuError {
    I2c(i2c::Error),
    Timeout,
}

impl Mpu6050 {
    pub async fn new(mut i2c: I2c<'static, I2C0, Async>, addr: u8) -> Result<Self, MpuError> {
        let result = with_timeout(Duration::from_millis(10), i2c.write(addr, &[0x6B, 0x00])).await;

        match result {
            Ok(Ok(())) => {
                embassy_time::Timer::after_millis(100).await;
                Ok(Self { i2c, addr })
            }
            Ok(Err(e)) => {
                message_usb("MPU6050 INIT ERROR: Unknown");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::I2c(e))
            }
            Err(_) => {
                message_usb("MPU6050 INIT ERROR: Timeout");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::Timeout)
            }
        }
    }

    pub async fn config(&mut self) -> Result<(), MpuError> {
        let result = with_timeout(
            Duration::from_millis(10),
            self.i2c.write(self.addr, &[0x1A, 0x02]),
        )
        .await;

        match result {
            Ok(Ok(())) => {
                embassy_time::Timer::after_millis(100).await;
                Ok(())
            }
            Ok(Err(e)) => {
                message_usb("MPU6050 CONFIG ERROR: Unknown");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::I2c(e))
            }
            Err(_) => {
                message_usb("MPU6050 CONFIG ERROR: Timeout");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::Timeout)
            }
        }
    }

    pub async fn accel(&mut self) -> Result<[i16; 3], MpuError> {
        let mut b = [0u8; 6];

        let result = with_timeout(
            Duration::from_millis(600),
            self.i2c.write_read(self.addr, &[0x3B], &mut b),
        )
        .await;

        match result {
            Ok(Ok(())) => Ok([
                i16::from_be_bytes([b[0], b[1]]),
                i16::from_be_bytes([b[2], b[3]]),
                i16::from_be_bytes([b[4], b[5]]),
            ]),
            Ok(Err(e)) => {
                message_usb("MPU6050 ACCEL ERROR: Unknown");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::I2c(e))
            }
            Err(_) => {
                message_usb("MPU6050 ACCEL ERROR: Timeout");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::Timeout)
            }
        }
    }

    pub async fn gyro(&mut self) -> Result<[i16; 3], MpuError> {
        let mut b = [0u8; 6];

        let result = with_timeout(
            Duration::from_millis(600),
            self.i2c.write_read(self.addr, &[0x43], &mut b),
        )
        .await;

        match result {
            Ok(Ok(())) => Ok([
                i16::from_be_bytes([b[0], b[1]]),
                i16::from_be_bytes([b[2], b[3]]),
                i16::from_be_bytes([b[4], b[5]]),
            ]),
            Ok(Err(e)) => {
                message_usb("MPU6050 GYRO ERROR: Unknown");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::I2c(e))
            }
            Err(_) => {
                message_usb("MPU6050 GYRO ERROR: Timeout");
                ERROR_SIGNAL.signal(true);
                Err(MpuError::Timeout)
            }
        }
    }
}

fn message_usb(tekst: &str) {
    if let Ok(s) = String::<32>::try_from(tekst) {
        let _ = USB_MESSAGES.try_send(s);
    }
}
