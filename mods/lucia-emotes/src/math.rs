//! Compact math primitives (`Vec3`, `Quat`, `joaat32`, `cs_joaat32`, `pack_world_pos`).

#![allow(dead_code)]

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };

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
    pub fn lerp(self, o: Self, t: f32) -> Self {
        Self::new(
            self.x + (o.x - self.x) * t,
            self.y + (o.y - self.y) * t,
            self.z + (o.z - self.z) * t,
        )
    }

    #[inline]
    pub fn rotate_z(self, yaw: f32) -> Self {
        let (s, c) = yaw.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c, self.z)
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
    pub fn from_axis_angle(axis: Vec3, rad: f32) -> Self {
        let half = rad * 0.5;
        let (s, c) = half.sin_cos();
        let len = axis.len().max(1e-8);
        Self::new(axis.x / len * s, axis.y / len * s, axis.z / len * s, c).normalize()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let n = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if n < 1e-8 || !n.is_finite() {
            Self::IDENTITY
        } else {
            let inv = 1.0 / n;
            Self::new(self.x * inv, self.y * inv, self.z * inv, self.w * inv)
        }
    }

    #[inline]
    pub fn conj(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    #[inline]
    pub fn mul(self, o: Self) -> Self {
        Self::new(
            self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        )
    }

    #[inline]
    pub fn rotate_vec(self, v: Vec3) -> Vec3 {
        let qv = Vec3::new(self.x, self.y, self.z);
        let t = qv.cross(v).scale(2.0);
        v.add(t.scale(self.w)).add(qv.cross(t))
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
        let theta_0 = dot.clamp(-1.0, 1.0).acos();
        let theta = theta_0 * t;
        let sin_t = theta.sin();
        let sin_t0 = theta_0.sin().max(1e-6);
        let s0 = theta.cos() - dot * sin_t / sin_t0;
        let s1 = sin_t / sin_t0;
        Self::new(
            self.x * s0 + b.x * s1,
            self.y * s0 + b.y * s1,
            self.z * s0 + b.z * s1,
            self.w * s0 + b.w * s1,
        )
        .normalize()
    }
}

/// Standard RAGE case-insensitive lowercase Jenkins one-at-a-time hash.
#[inline]
pub const fn joaat32(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h = 0u32;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let lo = if b >= b'A' && b <= b'Z' { b + 32 } else { b };
        h = h.wrapping_add(lo as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// RAGE case-sensitive Jenkins one-at-a-time hash.
#[inline]
pub const fn cs_joaat32(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h = 0u32;
    let mut i = 0usize;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

const SECTOR: f32 = 32.0;

/// Unpacks a 16-byte RAGE 9 entity/camFrame packed world position (`x + sx*32, y + sy*32, z`).
/// Matches `mods/intimacy/src/math.rs` (verified against `game_scarlett_master.exe` 1.0.2.1).
#[inline]
pub fn unpack_world_pos(raw: [u32; 4]) -> Vec3 {
    let lx = f32::from_bits(raw[0]);
    let ly = f32::from_bits(raw[1]);
    let z = f32::from_bits(raw[2]);
    let sx = (raw[3] & 0xFFFF) as i16 as f32;
    let sy = (raw[3] >> 16) as i16 as f32;
    Vec3::new(lx + sx * SECTOR, ly + sy * SECTOR, z)
}

/// Packs a world position into RAGE 9's 16-byte sector representation (`[lx, ly, z, sx|sy<<16]`).
#[inline]
pub fn pack_world_pos(p: Vec3) -> [u32; 4] {
    let sx = (p.x / SECTOR).floor() as i32;
    let sy = (p.y / SECTOR).floor() as i32;
    let lx = p.x - (sx as f32) * SECTOR;
    let ly = p.y - (sy as f32) * SECTOR;
    let packed_sec = ((sx as i16 as u16) as u32) | (((sy as i16 as u16) as u32) << 16);
    [lx.to_bits(), ly.to_bits(), p.z.to_bits(), packed_sec]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_world_pos_round_trips_all_quadrants() {
        let samples = [
            Vec3::new(-2221.13, -5450.35, 3.43), // Key Lento / Mandy's house
            Vec3::new(-678.25, 1229.50, 2.74),   // Jack of Hearts strip club
            Vec3::new(1425.75, -310.125, 18.5),  // Vice City East
            Vec3::new(0.0, 0.0, 1.0),            // Origin
            Vec3::new(-32.0, 32.0, -0.5),        // Exact sector boundary
        ];
        for p in samples {
            let packed = pack_world_pos(p);
            let back = unpack_world_pos(packed);
            assert!(back.dist(p) < 1e-4, "round-trip mismatch for {p:?}: packed={packed:#x?} -> {back:?}");
        }
        // Non-origin coordinates MUST encode non-zero 32 m sector indices in word 3.
        let key_lento = pack_world_pos(Vec3::new(-2221.13, -5450.35, 3.43));
        assert_ne!(key_lento[3], 0);
        assert_eq!((key_lento[3] & 0xFFFF) as i16, -70);
        assert_eq!((key_lento[3] >> 16) as i16, -171);
    }
}
