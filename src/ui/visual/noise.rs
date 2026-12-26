//! The noises the scenes make their clouds, rays and rocks of: the same at
//! the same place every time.

/// A number in 0..1 of a whole one, always the same.
fn hashed(i: i32, seed: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9e37_79b1) ^ seed.wrapping_mul(0x85eb_ca77);
    x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
    x = (x ^ (x >> 12)).wrapping_mul(0x297a_2d39);
    ((x ^ (x >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// Smooth noise in 0..1, a bump to a unit of `x`.
pub fn noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let t = x - i;
    let (a, b) = (hashed(i as i32, seed), hashed(i as i32 + 1, seed));
    a + (b - a) * t * t * (3.0 - 2.0 * t)
}

/// As `noise`, straight between its points: rock.
pub fn crag(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let (a, b) = (hashed(i as i32, seed), hashed(i as i32 + 1, seed));
    a + (b - a) * (x - i)
}

/// A lattice point's value, -1 to 1.
fn hash_2d(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x27d4_eb2d) ^ (y as u32).wrapping_mul(0x1656_67b1);
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h as f32 * (2.0 / u32::MAX as f32) - 1.0
}

/// Value noise: the lattice's values blended smoothly.
fn noise_2d(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = (x - fx, y - fy);
    let (ix, iy) = (fx as i32, fy as i32);
    let (u, v) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let (a, b) = (hash_2d(ix, iy), hash_2d(ix.wrapping_add(1), iy));
    let (c, d) = (hash_2d(ix, iy.wrapping_add(1)), hash_2d(ix.wrapping_add(1), iy.wrapping_add(1)));
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

/// `octaves` of noise, each twice as fine as the last, turned, and half
/// its weight; about -1 to 1.
pub fn fbm(x: f32, y: f32, octaves: usize) -> f32 {
    fbm_seen(x, y, octaves, 0.0)
}

/// As `fbm`, seen in points `wide` (in the noise's cells): what is too fine
/// for them fades out, where it would only flicker from point to point.
pub fn fbm_seen(mut x: f32, mut y: f32, octaves: usize, mut wide: f32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 1.0, 0.0);
    for _ in 0..octaves {
        let seen = (1.6 - 2.0 * wide).clamp(0.0, 1.0);
        if seen > 0.0 {
            sum += weight * seen * noise_2d(x, y);
        }
        wide *= 2.0;
        total += weight;
        (x, y) = (1.6 * x + 1.2 * y + 17.3, -1.2 * x + 1.6 * y + 3.1);
        weight *= 0.5;
    }
    sum / total
}
