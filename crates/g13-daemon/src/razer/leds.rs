use super::{ZONES, protocol as p};
use std::time::{Duration, Instant};

/// Each zone can accept its write even if the next USB transfer fails.
#[derive(Default)]
pub(super) struct Applied {
    brightness: [Option<u8>; 2],
    colors: [Option<[u8; 3]>; 2],
}

impl Applied {
    pub(super) fn apply(
        &mut self,
        colors: [[u8; 3]; 2],
        brightness: u8,
        verify: bool,
        mut io: impl FnMut(p::Report) -> Result<p::Report, String>,
    ) -> Result<(), String> {
        for (i, zone) in ZONES.into_iter().enumerate() {
            if self.brightness[i] != Some(brightness) {
                self.brightness[i] = None;
                io(p::set_brightness(
                    0x1f,
                    zone,
                    (u16::from(brightness) * 255 / 100) as u8,
                ))?;
                self.brightness[i] = Some(brightness);
            }
            if !verify && self.colors[i] == Some(colors[i]) {
                continue;
            }
            self.colors[i] = None;
            let write = io(p::color(0x1f, zone, colors[i]));
            match write {
                Err(error) if p::usb_timeout(&error) => {
                    // The SET may have succeeded before its acknowledgement
                    // timed out. Query this zone before sending another color.
                    let confirmed = io(p::effect(0x1f, zone))
                        .is_ok_and(|r| r[6] >= 9 && static_color(&r, zone, colors[i]));
                    if !confirmed {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
                Ok(_) if verify => {
                    if !static_color(&io(p::effect(0x1f, zone))?, zone, colors[i]) {
                        return Err("The Naga did not confirm its requested color. Close other lighting software.".into());
                    }
                }
                Ok(_) => {}
            }
            self.colors[i] = Some(colors[i]);
        }
        Ok(())
    }
}

fn static_color(reply: &p::Report, zone: u8, color: [u8; 3]) -> bool {
    reply[10] == zone && reply[11] == 1 && reply[15..18] == color
}

pub(super) struct Retry {
    pub at: Instant,
    delay: Duration,
    pub message: String,
}
impl Retry {
    pub(super) fn after(previous: Option<&Self>, now: Instant, error: String) -> Self {
        let delay = previous.map_or(Duration::from_millis(100), |last| {
            (last.delay * 2).min(Duration::from_secs(2))
        });
        Self {
            at: now + delay,
            delay,
            message: if p::usb_timeout(&error) {
                "Naga lighting timed out. Retrying automatically.".into()
            } else {
                error
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TIMEOUT: &str = "Naga USB timeout 0f/02 receive";

    #[test]
    fn lost_acknowledgement_uses_readback_without_replaying_the_write() {
        let desired = [[1, 2, 3], [4, 5, 6]];
        let mut applied = Applied::default();
        let mut calls = Vec::new();
        applied
            .apply(desired, 100, false, |r| {
                calls.push((r[8], r[10]));
                match (r[8], r[10]) {
                    (2, 4) => Err(TIMEOUT.into()),
                    (0x82, 4) => Ok(p::color(0x1f, 4, desired[0])),
                    _ => Ok(r),
                }
            })
            .unwrap();
        assert_eq!(calls, [(4, 4), (2, 4), (0x82, 4), (4, 5), (2, 5)]);
        applied
            .apply(desired, 100, false, |_| panic!("already applied"))
            .unwrap();
    }

    #[test]
    fn partial_frame_retries_with_latest_colors_and_confirmed_brightness() {
        let mut applied = Applied::default();
        let desired = [[1, 2, 3], [0, 0, 0]];
        let result = applied.apply(desired, 100, false, |r| match (r[8], r[10]) {
            (2, 5) => Err(TIMEOUT.into()),
            (0x82, 5) => {
                // truncated zero-filled reply cannot confirm black
                let mut reply = p::color(0x1f, 5, [0; 3]);
                reply[6] = 6;
                Ok(reply)
            }
            _ => Ok(r),
        });
        assert_eq!(result.unwrap_err(), TIMEOUT);
        let next = [desired[0], [7, 8, 9]];
        let mut calls = Vec::new();
        applied
            .apply(next, 100, false, |r| {
                calls.push(r);
                Ok(r)
            })
            .unwrap();
        assert_eq!(calls, [p::color(0x1f, 5, next[1])]);
    }

    #[test]
    fn another_timeout_backs_off_and_recovery_resets_the_delay() {
        let now = Instant::now();
        let mut retry = None;
        for ms in [100, 200, 400, 800, 1600, 2000, 2000] {
            retry = Some(Retry::after(retry.as_ref(), now, TIMEOUT.into()));
            assert_eq!(retry.as_ref().unwrap().at, now + Duration::from_millis(ms));
        }
        assert_eq!(Retry::after(None, now, TIMEOUT.into()).at, now + Duration::from_millis(100));
        let busy = Retry::after(None, now, "Razer device is busy".into());
        assert_eq!(busy.message, "Razer device is busy");
    }
}
