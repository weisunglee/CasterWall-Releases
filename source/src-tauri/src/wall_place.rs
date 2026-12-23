use serde::{Deserialize, Serialize};

const REACH: i32 = 1 << 20;
const EDGE: u32 = 1 << 15;
const GRIP: (f64, f64) = (160., 80.);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn valid(&self) -> bool {
        self.x.abs() <= REACH
            && self.y.abs() <= REACH
            && (1..=EDGE).contains(&self.width)
            && (1..=EDGE).contains(&self.height)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    monitor: Rect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rect: Option<Rect>,
    #[serde(default)]
    maximized: bool,
    #[serde(default)]
    fullscreen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub monitor: Rect,
    pub scale: f64,
    pub work: (i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Desktop {
    Shared,
    PerScreen,
}

impl Desktop {
    pub const fn here() -> Self {
        if cfg!(target_os = "macos") {
            Self::PerScreen
        } else {
            Self::Shared
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Pixels {
        x: i32,
        y: i32,
        size: Option<(u32, u32)>,
    },
    Points {
        x: f64,
        y: f64,
        size: Option<(f64, f64)>,
    },
}

#[derive(Debug, PartialEq)]
pub struct Target {
    pub spot: Spot,
    pub scale: f64,
    pub maximized: bool,
    pub fullscreen: bool,
}

fn overlap(from: f64, length: f64, other: f64, extent: f64) -> f64 {
    (from + length).min(other + extent) - from.max(other)
}

fn gripped(
    desktop: Desktop,
    (x, y, width, height): (f64, f64, f64, f64),
    area: (f64, f64, f64, f64),
) -> bool {
    let grip = (GRIP.0.min(width), GRIP.1.min(height));
    overlap(x, width, area.0, area.2) >= grip.0
        && overlap(y, grip.1, area.1, area.3) >= grip.1 / 2.
        && (desktop == Desktop::PerScreen || y >= area.1)
}

impl Screen {
    fn scale(&self) -> f64 {
        if self.scale > 0. {
            self.scale
        } else {
            1.
        }
    }

    fn points(&self) -> (f64, f64, f64, f64) {
        let scale = self.scale();
        (
            f64::from(self.monitor.x) / scale,
            f64::from(self.monitor.y) / scale,
            f64::from(self.monitor.width) / scale,
            f64::from(self.monitor.height) / scale,
        )
    }

    fn pixels(&self) -> (f64, f64, f64, f64) {
        (
            f64::from(self.monitor.x),
            f64::from(self.monitor.y),
            f64::from(self.monitor.width),
            f64::from(self.monitor.height),
        )
    }

    pub fn origin(&self, desktop: Desktop) -> Spot {
        match desktop {
            Desktop::Shared => Spot::Pixels {
                x: self.work.0,
                y: self.work.1,
                size: None,
            },
            Desktop::PerScreen => Spot::Points {
                x: f64::from(self.work.0) / self.scale(),
                y: f64::from(self.work.1) / self.scale(),
                size: None,
            },
        }
    }
}

pub fn shown(
    desktop: Desktop,
    screens: &[Screen],
    outer: (i32, i32),
    size: (u32, u32),
    scale: f64,
) -> bool {
    let scale = if scale > 0. { scale } else { 1. };
    let (x, y) = (f64::from(outer.0), f64::from(outer.1));
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    screens.iter().any(|screen| match desktop {
        Desktop::Shared => {
            let own = screen.scale();
            gripped(
                desktop,
                (x / own, y / own, width / own, height / own),
                screen.points(),
            )
        }
        Desktop::PerScreen => gripped(
            desktop,
            (x / scale, y / scale, width / scale, height / scale),
            screen.points(),
        ),
    })
}

impl Place {
    pub fn valid(&self) -> bool {
        self.monitor.valid()
            && self.rect.is_none_or(|rect| rect.valid())
            && (self.rect.is_some() || self.maximized || self.fullscreen)
    }

    pub fn seen(
        screen: &Screen,
        outer: (i32, i32),
        size: (u32, u32),
        maximized: bool,
        fullscreen: bool,
    ) -> Self {
        let scale = screen.scale();
        let rect = (!maximized && !fullscreen).then(|| Rect {
            x: (f64::from(outer.0 - screen.monitor.x) / scale).round() as i32,
            y: (f64::from(outer.1 - screen.monitor.y) / scale).round() as i32,
            width: (f64::from(size.0) / scale).round() as u32,
            height: (f64::from(size.1) / scale).round() as u32,
        });
        Self {
            monitor: screen.monitor,
            rect,
            maximized: maximized && !fullscreen,
            fullscreen,
        }
    }

    pub fn settled(mut self, earlier: Option<&Self>) -> Self {
        let same = earlier.filter(|place| place.monitor == self.monitor);
        if self.rect.is_none() {
            self.rect = same.and_then(|place| place.rect);
        }
        if self.fullscreen {
            self.maximized = same.is_some_and(|place| place.maximized);
        }
        self
    }

    fn screen<'a>(&self, screens: &'a [Screen]) -> Option<&'a Screen> {
        screens.iter().find(|screen| screen.monitor == self.monitor)
    }

    pub fn target(&self, screens: &[Screen], desktop: Desktop) -> Option<Target> {
        let screen = self.screen(screens)?;
        let scale = screen.scale();
        let (maximized, fullscreen) = (self.maximized, self.fullscreen);
        let Some(rect) = self.rect else {
            return Some(Target {
                spot: screen.origin(desktop),
                scale,
                maximized,
                fullscreen,
            });
        };
        let area = screen.points();
        let width = f64::from(rect.width).min(area.2);
        let height = f64::from(rect.height).min(area.3);
        let (x, y) = (f64::from(rect.x), f64::from(rect.y));
        if !gripped(desktop, (x, y, width, height), (0., 0., area.2, area.3)) {
            return None;
        }
        let spot = match desktop {
            Desktop::Shared => {
                let pixels = screen.pixels();
                Spot::Pixels {
                    x: (pixels.0 + (x * scale).round()) as i32,
                    y: (pixels.1 + (y * scale).round()) as i32,
                    size: Some((
                        (width * scale).round() as u32,
                        (height * scale).round() as u32,
                    )),
                }
            }
            Desktop::PerScreen => Spot::Points {
                x: area.0 + x,
                y: area.1 + y,
                size: Some((width, height)),
            },
        };
        Some(Target {
            spot,
            scale,
            maximized,
            fullscreen,
        })
    }
}

pub fn hold(
    away: &mut Option<Option<Place>>,
    saved: Option<&Place>,
    now: &Place,
    screens: &[Screen],
) -> bool {
    match away {
        Some(Some(first)) if first == now => true,
        Some(Some(_)) => {
            *away = None;
            false
        }
        Some(None) => {
            *away = Some(Some(now.clone()));
            true
        }
        None if saved.is_some_and(|place| place.screen(screens).is_none()) => {
            *away = Some(Some(now.clone()));
            true
        }
        None => false,
    }
}


