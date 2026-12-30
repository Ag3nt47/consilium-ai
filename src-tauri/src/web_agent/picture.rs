//! Compares two pictures of a page, for a saved test that watches how it looks.

/// How far one colour may be off before a point counts as changed: letters are drawn a little
/// differently from one run to the next.
const SLACK: u8 = 24;
/// The part of a picture that may change before the test says so.
pub const ALLOWED: f64 = 0.002;

fn read(png: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|e| format!("A picture could not be read: {e}"))?;
    let mut points = vec![0; reader.output_buffer_size().ok_or("A picture is too large.")?];
    let info = reader.next_frame(&mut points).map_err(|e| format!("A picture could not be read: {e}"))?;
    if info.color_type != png::ColorType::Rgba { return Err("A picture is of a kind that cannot be compared.".into()) }
    points.truncate(info.buffer_size());
    Ok((info.width, info.height, points))
}

/// The part of the points that differ, from 0 to 1. Pictures of two sizes differ altogether.
pub fn difference(before: &[u8], after: &[u8]) -> Result<f64, String> {
    let ((w, h, a), (w2, h2, b)) = (read(before)?, read(after)?);
    if (w, h) != (w2, h2) || a.is_empty() { return Ok(1.0) }
    let changed = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).filter(|(a, b)| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > SLACK)).count();
    Ok(changed as f64 / (a.len() / 4) as f64)
}

#[cfg(test)]
pub(super) fn painted(width: u32, height: u32, point: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let points: Vec<u8> = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| point(x, y)).collect();
    encoder.write_header().unwrap().write_image_data(&points).unwrap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_measured_and_a_shade_is_not_one() {
        let plain = painted(100, 10, |_, _| [200, 200, 200, 255]);
        assert_eq!(difference(&plain, &painted(100, 10, |_, _| [210, 195, 200, 255])).unwrap(), 0.0);
        assert_eq!(difference(&plain, &painted(100, 10, |x, _| if x < 25 { [0, 0, 0, 255] } else { [200, 200, 200, 255] })).unwrap(), 0.25);
        assert_eq!(difference(&plain, &painted(50, 10, |_, _| [200, 200, 200, 255])).unwrap(), 1.0);
        assert!(difference(&plain, b"not a picture").is_err());
    }
}
