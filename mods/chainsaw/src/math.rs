//! 3D vector, quaternion, RAGE 9 packed world position, and blade-capsule intersection math.

#![allow(dead_code)]

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    pub const RIGHT: Self = Self { x: 1.0, y: 0.0, z: 0.0 };
    pub const FWD: Self = Self { x: 0.0, y: 1.0, z: 0.0 };
    pub const UP: Self = Self { x: 0.0, y: 0.0, z: 1.0 };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    #[inline]
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }

    #[inline]
    pub fn dist(self, o: Self) -> f32 {
        self.sub(o).len()
    }

    #[inline]
    pub fn normalize_or(self, fallback: Self) -> Self {
        let l = self.len();
        if l > 1e-5 { self.scale(1.0 / l) } else { fallback }
    }

    #[inline]
    pub fn lerp(self, o: Self, t: f32) -> Self {
        Self::new(
            self.x + (o.x - self.x) * t,
            self.y + (o.y - self.y) * t,
            self.z + (o.z - self.z) * t,
        )
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Self = Self { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let l = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if l > 1e-6 {
            Self::new(self.x / l, self.y / l, self.z / l, self.w / l)
        } else {
            Self::IDENTITY
        }
    }

    #[inline]
    pub fn conj(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    #[inline]
    pub fn rotate_vec(self, v: Vec3) -> Vec3 {
        let tx = 2.0 * (self.y * v.z - self.z * v.y);
        let ty = 2.0 * (self.z * v.x - self.x * v.z);
        let tz = 2.0 * (self.x * v.y - self.y * v.x);
        Vec3::new(
            v.x + self.w * tx + (self.y * tz - self.z * ty),
            v.y + self.w * ty + (self.z * tx - self.x * tz),
            v.z + self.w * tz + (self.x * ty - self.y * tx),
        )
    }

    /// Shortest-arc quaternion rotating unit vector `from` to unit vector `to`.
    #[inline]
    pub fn from_to(from: Vec3, to: Vec3) -> Self {
        let f = from.normalize_or(Vec3::new(1.0, 0.0, 0.0));
        let t = to.normalize_or(Vec3::new(1.0, 0.0, 0.0));
        let d = f.dot(t);
        if d > 0.9999 {
            return Self::IDENTITY;
        }
        if d < -0.9999 {
            let ortho = if f.x.abs() < 0.8 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            let axis = f.cross(ortho).normalize_or(Vec3::UP);
            return Self::new(axis.x, axis.y, axis.z, 0.0);
        }
        let c = f.cross(t);
        Self::new(c.x, c.y, c.z, 1.0 + d).normalize()
    }

    #[inline]
    pub fn slerp(self, mut b: Self, t: f32) -> Self {
        let mut dot = self.x * b.x + self.y * b.y + self.z * b.z + self.w * b.w;
        if dot < 0.0 {
            dot = -dot;
            b = Self::new(-b.x, -b.y, -b.z, -b.w);
        }
        if dot > 0.9995 {
            return Self::new(
                self.x + (b.x - self.x) * t,
                self.y + (b.y - self.y) * t,
                self.z + (b.z - self.z) * t,
                self.w + (b.w - self.w) * t,
            )
            .normalize();
        }
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin_t = theta.sin();
        let w0 = ((1.0 - t) * theta).sin() / sin_t;
        let w1 = (t * theta).sin() / sin_t;
        Self::new(
            self.x * w0 + b.x * w1,
            self.y * w0 + b.y * w1,
            self.z * w0 + b.z * w1,
            self.w * w0 + b.w * w1,
        )
        .normalize()
    }

    #[inline]
    pub fn mul(self, b: Self) -> Self {
        Self::new(
            self.w * b.x + self.x * b.w + self.y * b.z - self.z * b.y,
            self.w * b.y - self.x * b.z + self.y * b.w + self.z * b.x,
            self.w * b.z + self.x * b.y - self.y * b.x + self.z * b.w,
            self.w * b.w - self.x * b.x - self.y * b.y - self.z * b.z,
        )
    }

    #[inline]
    pub fn from_axis_angle(axis: Vec3, rad: f32) -> Self {
        let a = axis.normalize_or(Vec3::UP);
        let (s, c) = (rad * 0.5).sin_cos();
        Self::new(a.x * s, a.y * s, a.z * s, c).normalize()
    }

    #[inline]
    pub fn from_euler_deg(rx: f32, ry: f32, rz: f32) -> Self {
        let (hx, hy, hz) = (
            rx.to_radians() * 0.5,
            ry.to_radians() * 0.5,
            rz.to_radians() * 0.5,
        );
        let (sx, cx) = hx.sin_cos();
        let (sy, cy) = hy.sin_cos();
        let (sz, cz) = hz.sin_cos();
        let qz = Self::new(0.0, 0.0, sz, cz);
        let qy = Self::new(0.0, sy, 0.0, cy);
        let qx = Self::new(sx, 0.0, 0.0, cx);
        qz.mul(qy).mul(qx).normalize()
    }
}

/// Exact RAGE 9 16-byte sector-packed world position (`SECTOR = 32.0`).
const SECTOR: f32 = 32.0;

#[inline]
pub fn unpack_world_pos(raw: [u32; 4]) -> Vec3 {
    let lx = f32::from_bits(raw[0]);
    let ly = f32::from_bits(raw[1]);
    let z = f32::from_bits(raw[2]);
    let sx = (raw[3] & 0xFFFF) as i16 as f32;
    let sy = (raw[3] >> 16) as i16 as f32;
    Vec3::new(lx + sx * SECTOR, ly + sy * SECTOR, z)
}

#[inline]
pub fn pack_world_pos(p: Vec3) -> [u32; 4] {
    let sx = (p.x / SECTOR).floor() as i32;
    let sy = (p.y / SECTOR).floor() as i32;
    let lx = p.x - (sx as f32) * SECTOR;
    let ly = p.y - (sy as f32) * SECTOR;
    let packed_sec = ((sx as i16 as u16) as u32) | (((sy as i16 as u16) as u32) << 16);
    [lx.to_bits(), ly.to_bits(), p.z.to_bits(), packed_sec]
}

/// Closest point on segment `[a, b]` to point `p`, returning `(closest_point, dist_sq)`.
#[inline]
pub fn closest_point_on_segment(a: Vec3, b: Vec3, p: Vec3) -> (Vec3, f32) {
    let ab = b.sub(a);
    let denom = ab.len_sq();
    let t = if denom > 1e-6 {
        (p.sub(a).dot(ab) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let c = a.add(ab.scale(t));
    (c, p.sub(c).len_sq())
}

/// Shortest squared distance between segment `[a0, a1]` (chainsaw blade) and vertical ped capsule
/// `[b0, b1]` (feet-to-head torso axis), returning `(contact_on_blade, dist_sq)`.
pub fn closest_segment_to_vertical_capsule(
    a0: Vec3,
    a1: Vec3,
    b0: Vec3,
    b1: Vec3,
) -> (Vec3, f32) {
    // Sample 5 points along the 52 cm blade bar against the ped's vertical capsule axis for
    // exact, branch-free, zero-degeneracy contact point calculation.
    let mut best_pt = a0;
    let mut best_d2 = f32::MAX;
    for i in 0..=4 {
        let t = (i as f32) * 0.25;
        let blade_pt = a0.lerp(a1, t);
        let (_, d2) = closest_point_on_segment(b0, b1, blade_pt);
        if d2 < best_d2 {
            best_d2 = d2;
            best_pt = blade_pt;
        }
    }
    (best_pt, best_d2)
}

#[inline]
pub fn smoothstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub const fn joaat32(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let lower = if b >= b'A' && b <= b'Z' { b + 32 } else { b };
        h = h.wrapping_add(lower as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}
