//! Mixed-DPI coordinate system and monitor topology math.

use serde::{Deserialize, Serialize};

/// Unique display identifier matching the underlying OS display ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DisplayId(pub u32);

/// Point in global virtual-desktop logical space (top-left origin of primary display, Y grows down).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LogicalPoint {
    pub x: f64,
    pub y: f64,
}

impl LogicalPoint {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Size in logical desktop units.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LogicalSize {
    pub width: f64,
    pub height: f64,
}

impl LogicalSize {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// Rectangle in global virtual-desktop logical space (top-left origin, Y grows down).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl LogicalRect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_points(a: LogicalPoint, b: LogicalPoint) -> Self {
        let min_x = a.x.min(b.x);
        let min_y = a.y.min(b.y);
        let max_x = a.x.max(b.x);
        let max_y = a.y.max(b.y);
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn contains(&self, pt: LogicalPoint) -> bool {
        pt.x >= self.x && pt.x <= self.right() && pt.y >= self.y && pt.y <= self.bottom()
    }

    pub fn intersect(&self, other: &LogicalRect) -> Option<LogicalRect> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(LogicalRect::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }
}

/// Point in single-display physical pixel space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhysicalPoint {
    pub x: i32,
    pub y: i32,
}

impl PhysicalPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

impl PhysicalSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// Rectangle in physical pixel space (top-left origin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn clamp_to_bounds(&self, max_w: u32, max_h: u32) -> Self {
        let x0 = self.x.max(0).min(max_w as i32);
        let y0 = self.y.max(0).min(max_h as i32);
        let x1 = (self.x.saturating_add(self.width as i32))
            .max(x0)
            .min(max_w as i32);
        let y1 = (self.y.saturating_add(self.height as i32))
            .max(y0)
            .min(max_h as i32);
        Self {
            x: x0,
            y: y0,
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
        }
    }

    pub fn to_logical(&self, scale_factor: f32) -> RectF {
        let s = scale_factor.max(0.1);
        RectF::new(
            self.x as f32 / s,
            self.y as f32 / s,
            self.width as f32 / s,
            self.height as f32 / s,
        )
    }

    pub fn from_logical_rect_f(rect: RectF, scale_factor: f32) -> Self {
        let r = rect.normalized();
        let s = scale_factor.max(0.1);
        Self {
            x: (r.x * s).round() as i32,
            y: (r.y * s).round() as i32,
            width: (r.width * s).round().max(1.0) as u32,
            height: (r.height * s).round().max(1.0) as u32,
        }
    }
}

/// 2D floating-point point used in document-local logical canvas space.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance_to(self, other: PointF) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }
}

/// 2D floating-point rectangle used in document-local logical canvas space.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_points(a: PointF, b: PointF) -> Self {
        let min_x = a.x.min(b.x);
        let min_y = a.y.min(b.y);
        let max_x = a.x.max(b.x);
        let max_y = a.y.max(b.y);
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    }

    pub fn normalized(self) -> Self {
        let (x, width) = if self.width < 0.0 {
            (self.x + self.width, -self.width)
        } else {
            (self.x, self.width)
        };
        let (y, height) = if self.height < 0.0 {
            (self.y + self.height, -self.height)
        } else {
            (self.y, self.height)
        };
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn center(self) -> PointF {
        PointF::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    pub fn contains(self, pt: PointF) -> bool {
        let r = self.normalized();
        pt.x >= r.x && pt.x <= r.right() && pt.y >= r.y && pt.y <= r.bottom()
    }

    pub fn expanded(self, pad: f32) -> Self {
        let r = self.normalized();
        Self {
            x: r.x - pad,
            y: r.y - pad,
            width: (r.width + pad * 2.0).max(0.0),
            height: (r.height + pad * 2.0).max(0.0),
        }
    }

    pub fn union(self, other: Self) -> Self {
        let a = self.normalized();
        let b = other.normalized();
        let x0 = a.x.min(b.x);
        let y0 = a.y.min(b.y);
        let x1 = a.right().max(b.right());
        let y1 = a.bottom().max(b.bottom());
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn translate(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.width, self.height)
    }
}

/// Metadata describing an active OS display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: DisplayId,
    pub name: String,
    pub logical_rect: LogicalRect,
    pub physical_size: PhysicalSize,
    pub scale_factor: f32,
    pub is_primary: bool,
}

/// Visible OS window geometry entry (ordered front-to-back by Z-order).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowRectInfo {
    pub window_id: u32,
    pub owner_pid: i32,
    pub title: String,
    pub owner_name: String,
    pub logical_rect: LogicalRect,
    pub z_order: usize,
}

/// Multi-monitor topology managing mixed-DPI conversions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MonitorTopology {
    pub monitors: Vec<MonitorInfo>,
}

impl MonitorTopology {
    pub fn new(monitors: Vec<MonitorInfo>) -> Self {
        Self { monitors }
    }

    pub fn monitor_by_id(&self, id: DisplayId) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|m| m.id == id)
    }

    pub fn primary_monitor(&self) -> Option<&MonitorInfo> {
        self.monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| self.monitors.first())
    }

    pub fn monitor_at_logical_point(&self, pt: LogicalPoint) -> Option<&MonitorInfo> {
        self.monitors.iter().find(|m| m.logical_rect.contains(pt))
    }

    pub fn desktop_bounds(&self) -> LogicalRect {
        let Some(first) = self.monitors.first() else {
            return LogicalRect::default();
        };
        let mut x0 = first.logical_rect.x;
        let mut y0 = first.logical_rect.y;
        let mut x1 = first.logical_rect.right();
        let mut y1 = first.logical_rect.bottom();
        for m in &self.monitors[1..] {
            x0 = x0.min(m.logical_rect.x);
            y0 = y0.min(m.logical_rect.y);
            x1 = x1.max(m.logical_rect.right());
            y1 = y1.max(m.logical_rect.bottom());
        }
        LogicalRect::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn logical_to_physical(
        &self,
        monitor_id: DisplayId,
        pt: LogicalPoint,
    ) -> Option<PhysicalPoint> {
        let m = self.monitor_by_id(monitor_id)?;
        let scale = f64::from(m.scale_factor.max(0.1));
        let px = ((pt.x - m.logical_rect.x) * scale).round() as i32;
        let py = ((pt.y - m.logical_rect.y) * scale).round() as i32;
        Some(PhysicalPoint::new(px, py))
    }

    pub fn physical_to_logical(
        &self,
        monitor_id: DisplayId,
        pt: PhysicalPoint,
    ) -> Option<LogicalPoint> {
        let m = self.monitor_by_id(monitor_id)?;
        let scale = f64::from(m.scale_factor.max(0.1));
        Some(LogicalPoint::new(
            m.logical_rect.x + f64::from(pt.x) / scale,
            m.logical_rect.y + f64::from(pt.y) / scale,
        ))
    }

    pub fn logical_rect_to_physical(
        &self,
        monitor_id: DisplayId,
        rect: LogicalRect,
    ) -> Option<PhysicalRect> {
        let m = self.monitor_by_id(monitor_id)?;
        let clipped = rect.intersect(&m.logical_rect)?;
        let scale = f64::from(m.scale_factor.max(0.1));
        let px = ((clipped.x - m.logical_rect.x) * scale).round() as i32;
        let py = ((clipped.y - m.logical_rect.y) * scale).round() as i32;
        let pw = (clipped.width * scale).round().max(1.0) as u32;
        let ph = (clipped.height * scale).round().max(1.0) as u32;
        Some(
            PhysicalRect::new(px, py, pw, ph)
                .clamp_to_bounds(m.physical_size.width, m.physical_size.height),
        )
    }

    pub fn physical_rect_to_logical(
        &self,
        monitor_id: DisplayId,
        rect: PhysicalRect,
    ) -> Option<LogicalRect> {
        let m = self.monitor_by_id(monitor_id)?;
        let scale = f64::from(m.scale_factor.max(0.1));
        Some(LogicalRect::new(
            m.logical_rect.x + f64::from(rect.x) / scale,
            m.logical_rect.y + f64::from(rect.y) / scale,
            f64::from(rect.width) / scale,
            f64::from(rect.height) / scale,
        ))
    }

    pub fn clip_logical_rect_to_monitor(
        &self,
        monitor_id: DisplayId,
        rect: LogicalRect,
    ) -> Option<LogicalRect> {
        let m = self.monitor_by_id(monitor_id)?;
        rect.intersect(&m.logical_rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_dpi_conversions_handle_offset_monitors() {
        let topology = MonitorTopology::new(vec![
            MonitorInfo {
                id: DisplayId(1),
                name: "Built-in Retina".into(),
                logical_rect: LogicalRect::new(0.0, 0.0, 1512.0, 982.0),
                physical_size: PhysicalSize::new(3024, 1964),
                scale_factor: 2.0,
                is_primary: true,
            },
            MonitorInfo {
                id: DisplayId(2),
                name: "External 4K".into(),
                logical_rect: LogicalRect::new(1512.0, 0.0, 2560.0, 1440.0),
                physical_size: PhysicalSize::new(3840, 2160),
                scale_factor: 1.5,
                is_primary: false,
            },
        ]);

        let pt = LogicalPoint::new(1612.0, 100.0);
        let hit = topology.monitor_at_logical_point(pt).unwrap();
        assert_eq!(hit.id, DisplayId(2));

        let phys = topology.logical_to_physical(DisplayId(2), pt).unwrap();
        assert_eq!(phys, PhysicalPoint::new(150, 150));

        let back = topology.physical_to_logical(DisplayId(2), phys).unwrap();
        assert!((back.x - 1612.0).abs() < 1e-6);
        assert!((back.y - 100.0).abs() < 1e-6);

        let rect = LogicalRect::new(1500.0, 10.0, 112.0, 100.0);
        let clipped_phys = topology
            .logical_rect_to_physical(DisplayId(2), rect)
            .unwrap();
        assert_eq!(clipped_phys, PhysicalRect::new(0, 15, 150, 150));
    }
}
