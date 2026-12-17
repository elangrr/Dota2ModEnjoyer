use std::io::Cursor;

use crate::error::{Error, Result};

const WHAT: &str = "a picture file";

const FORMAT_DXT5: u8 = 2;
const FORMAT_PNG: [u8; 2] = [16, 18];
const FORMAT_BGRA: u8 = 28;

const EXTRA_TRUE_SIZE: usize = 3;

const LUMA_CHROMA_NOTE: &[u8] = b"YCoCg";

const FAST_BOX_LIMIT: u32 = 4096;

const YCOCG_RECIP: [u32; 32] = {
    let mut table = [0u32; 32];
    let mut i = 0;
    while i < 32 {
        let scale = (i + 1) as u32;
        table[i] = (1u32 << 16).div_ceil(scale);
        i += 1;
    }
    table
};

#[inline(always)]
fn div_ycocg(diff: i32, recip: u32) -> i32 {
    let q = ((diff.unsigned_abs() * recip) >> 16) as i32;
    if diff < 0 { -q } else { q }
}

const LARGEST_SIDE: u32 = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub struct Texture<'a> {
    pub width: u32,
    pub height: u32,
    pub format: u8,
    pub true_size: Option<(u32, u32)>,
    pub luma_chroma: bool,
    pub data: &'a [u8],
}

pub fn archive_path(image: &str) -> String {
    format!("panorama/images/{image}_png.vtex_c")
}

pub fn read_texture(file: &[u8]) -> Result<Texture<'_>> {
    let cut_short = || Error::format(WHAT, "the file is cut short");
    let u16_at = |at: usize| file.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(cut_short);
    let u32_at = |at: usize| {
        file.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(cut_short)
    };

    let head_len = u32_at(0)?;
    let data_block = crate::resource::find_block(file, b"DATA", WHAT)?.ok_or_else(|| Error::format(WHAT, "there is no DATA block"))?;
    let (at, len) = (data_block.start, data_block.len);
    if len < 40 {
        return Err(Error::format(WHAT, "the DATA block is too short for a texture"));
    }
    let (width, height) = (u16_at(at + 20)? as u32, u16_at(at + 22)? as u32);

    let extras_at = at + 32 + u32_at(at + 32)?;
    let extra_count = u32_at(at + 36)?;
    let mut true_size = None;
    for index in 0..extra_count.min(64) {
        let entry = extras_at + 12 * index;
        if u32_at(entry)? == EXTRA_TRUE_SIZE && u32_at(entry + 8)? >= 6 {
            let size_at = entry + 4 + u32_at(entry + 4)?;
            let (true_width, true_height) = (u16_at(size_at + 2)? as u32, u16_at(size_at + 4)? as u32);
            let smaller = (1..=width).contains(&true_width) && (1..=height).contains(&true_height);
            true_size = smaller.then_some((true_width, true_height)).filter(|&size| size != (width, height));
        }
    }

    let head = file.get(..head_len).ok_or_else(cut_short)?;
    let luma_chroma = memchr::memmem::find(head, LUMA_CHROMA_NOTE).is_some();

    let texture = Texture {
        width,
        height,
        format: *file.get(at + 26).ok_or_else(cut_short)?,
        true_size,
        luma_chroma,
        data: file.get(head_len..).ok_or_else(cut_short)?,
    };
    let sides = [texture.width, texture.height];
    if sides.contains(&0) || sides.iter().any(|&side| side > LARGEST_SIDE) {
        return Err(Error::format(WHAT, format!("a picture of {} by {} is not believable", texture.width, texture.height)));
    }
    Ok(texture)
}

pub fn decode(file: &[u8]) -> Result<Picture> {
    let texture = read_texture(file)?;
    if texture.format == FORMAT_DXT5 {
        return decode_dxt5(&texture);
    }
    if texture.format == FORMAT_BGRA {
        return decode_bgra(&texture);
    }
    if FORMAT_PNG.contains(&texture.format) {
        let picture = decode_png(texture.data)?;
        return Ok(match texture.true_size {
            Some((width, height)) => picture.top_left(width, height),
            None => picture,
        });
    }
    Err(Error::format(WHAT, format!("pictures stored in format {} cannot be read yet", texture.format)))
}

impl Picture {
    pub fn top_left(mut self, width: u32, height: u32) -> Picture {
        if self.width == 0 || self.height == 0 || !self.has_valid_buffer() {
            return self;
        }
        let (width, height) = (width.min(self.width), height.min(self.height));
        if (width, height) == (self.width, self.height) {
            return self;
        }
        let row_len = self.width as usize * 4;
        let copy_len = width as usize * 4;
        if copy_len > 0 && row_len != copy_len {
            for row in 1..height as usize {
                let src = row * row_len;
                let dst = row * copy_len;
                self.rgba.copy_within(src..src + copy_len, dst);
            }
        }
        self.rgba.truncate(copy_len * height as usize);
        self.width = width;
        self.height = height;
        self
    }

    fn has_valid_buffer(&self) -> bool {
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(self.rgba.len())
    }

    pub fn fit_within(self, width: u32, height: u32) -> Picture {
        let (width, height) = (width.max(1), height.max(1));
        if (self.width <= width && self.height <= height) || self.width == 0 || self.height == 0 || !self.has_valid_buffer() {
            return self;
        }
        let (old_width, old_height) = (self.width as u64, self.height as u64);
        let by_width = width as u64 * old_height <= height as u64 * old_width;
        let (new_width, new_height) = if by_width {
            (width as u64, (old_height * width as u64 / old_width).max(1))
        } else {
            ((old_width * height as u64 / old_height).max(1), height as u64)
        };

        let row_stride = old_width as usize * 4;
        let out_row_stride = new_width as usize * 4;
        let x_ranges: Vec<(usize, usize, u32)> = (0..new_width)
            .map(|x| {
                let left = (x * old_width / new_width) as usize;
                let right = (((x + 1) * old_width / new_width).max(left as u64 + 1)).min(old_width) as usize;
                (left * 4, right * 4, (right - left) as u32)
            })
            .collect();
        let mut rgba = vec![0u8; (new_width * new_height * 4) as usize];
        let max_box_pixels = (old_width / new_width + 1).saturating_mul(old_height / new_height + 1);

        if max_box_pixels <= FAST_BOX_LIMIT as u64 {
            let base_cols = (old_width / new_width).max(1) as u32;
            if is_all_opaque(&self.rgba) {
                for (y, out_row) in rgba.chunks_exact_mut(out_row_stride).enumerate() {
                    let y = y as u64;
                    let top = (y * old_height / new_height) as usize;
                    let bottom = (((y + 1) * old_height / new_height).max(top as u64 + 1)).min(old_height) as usize;
                    let rows = (bottom - top) as u32;
                    let inv0 = (1u64 << 32).div_ceil((rows * base_cols) as u64);
                    let inv1 = (1u64 << 32).div_ceil((rows * (base_cols + 1)) as u64);
                    for (out_px, &(left_byte, right_byte, cols)) in out_row.as_chunks_mut::<4>().0.iter_mut().zip(&x_ranges) {
                        let (mut red, mut green, mut blue) = (0u32, 0u32, 0u32);
                        for source_y in top..bottom {
                            let row = source_y * row_stride;
                            for &pixel in self.rgba[row + left_byte..row + right_byte].as_chunks::<4>().0 {
                                red += pixel[0] as u32;
                                green += pixel[1] as u32;
                                blue += pixel[2] as u32;
                            }
                        }
                        let inv = if cols == base_cols {
                            inv0
                        } else if cols == base_cols + 1 {
                            inv1
                        } else {
                            (1u64 << 32).div_ceil((rows * cols) as u64)
                        };
                        *out_px = [
                            ((red as u64 * inv) >> 32) as u8,
                            ((green as u64 * inv) >> 32) as u8,
                            ((blue as u64 * inv) >> 32) as u8,
                            255,
                        ];
                    }
                }
            } else {
                for (y, out_row) in rgba.chunks_exact_mut(out_row_stride).enumerate() {
                    let y = y as u64;
                    let top = (y * old_height / new_height) as usize;
                    let bottom = (((y + 1) * old_height / new_height).max(top as u64 + 1)).min(old_height) as usize;
                    let rows = (bottom - top) as u32;
                    let count0 = rows * base_cols;
                    let count1 = rows * (base_cols + 1);
                    let inv_count0 = (1u64 << 32).div_ceil(count0 as u64);
                    let inv_count1 = (1u64 << 32).div_ceil(count1 as u64);
                    let inv_full0 = (1u64 << 50).div_ceil(count0 as u64 * 255);
                    let inv_full1 = (1u64 << 50).div_ceil(count1 as u64 * 255);
                    for (out_px, &(left_byte, right_byte, cols)) in out_row.as_chunks_mut::<4>().0.iter_mut().zip(&x_ranges) {
                        let (mut red, mut green, mut blue, mut alpha) = (0u32, 0u32, 0u32, 0u32);
                        for source_y in top..bottom {
                            let row = source_y * row_stride;
                            for &pixel in self.rgba[row + left_byte..row + right_byte].as_chunks::<4>().0 {
                                let opacity = pixel[3] as u32;
                                red += pixel[0] as u32 * opacity;
                                green += pixel[1] as u32 * opacity;
                                blue += pixel[2] as u32 * opacity;
                                alpha += opacity;
                            }
                        }
                        if alpha == 0 {
                            *out_px = [0, 0, 0, 0];
                            continue;
                        }
                        let count = rows * cols;
                        if alpha == count * 255 {
                            let inv_full = if cols == base_cols {
                                inv_full0
                            } else if cols == base_cols + 1 {
                                inv_full1
                            } else {
                                (1u64 << 50).div_ceil(count as u64 * 255)
                            };
                            *out_px = [
                                ((red as u64 * inv_full) >> 50) as u8,
                                ((green as u64 * inv_full) >> 50) as u8,
                                ((blue as u64 * inv_full) >> 50) as u8,
                                255,
                            ];
                            continue;
                        }
                        let inv_alpha = (1.0_f64 + 1e-10) / (alpha as f64);
                        let inv_count = if cols == base_cols {
                            inv_count0
                        } else if cols == base_cols + 1 {
                            inv_count1
                        } else {
                            (1u64 << 32).div_ceil(count as u64)
                        };
                        *out_px = [
                            (red as f64 * inv_alpha) as u8,
                            (green as f64 * inv_alpha) as u8,
                            (blue as f64 * inv_alpha) as u8,
                            ((alpha as u64 * inv_count) >> 32) as u8,
                        ];
                    }
                }
            }
        } else {
            for (y, out_row) in rgba.chunks_exact_mut(out_row_stride).enumerate() {
                let y = y as u64;
                let top = (y * old_height / new_height) as usize;
                let bottom = (((y + 1) * old_height / new_height).max(top as u64 + 1)).min(old_height) as usize;
                let rows = (bottom - top) as u64;
                for (out_px, &(left_byte, right_byte, cols)) in out_row.as_chunks_mut::<4>().0.iter_mut().zip(&x_ranges) {
                    let (mut red, mut green, mut blue, mut alpha) = (0u64, 0u64, 0u64, 0u64);
                    for source_y in top..bottom {
                        let row = source_y * row_stride;
                        for &pixel in self.rgba[row + left_byte..row + right_byte].as_chunks::<4>().0 {
                            let opacity = pixel[3] as u64;
                            red += pixel[0] as u64 * opacity;
                            green += pixel[1] as u64 * opacity;
                            blue += pixel[2] as u64 * opacity;
                            alpha += opacity;
                        }
                    }
                    let count = rows * cols as u64;
                    *out_px = match alpha {
                        0 => [0, 0, 0, 0],
                        _ => [(red / alpha) as u8, (green / alpha) as u8, (blue / alpha) as u8, (alpha / count) as u8],
                    };
                }
            }
        }
        Picture { width: new_width as u32, height: new_height as u32, rgba }
    }

    pub fn to_png(&self) -> Vec<u8> {
        if self.width == 0 || self.height == 0 || !self.has_valid_buffer() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("writing to memory cannot fail");
        writer.write_image_data(&self.rgba).expect("the pixels fit the size");
        writer.finish().expect("writing to memory cannot fail");
        out
    }
}

#[inline]
fn is_all_opaque(rgba: &[u8]) -> bool {
    let (chunks, rem) = rgba.as_chunks::<16>();
    for c in chunks {
        if (c[3] & c[7] & c[11] & c[15]) != 255 {
            return false;
        }
    }
    rem.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

fn decode_png(data: &[u8]) -> Result<Picture> {
    let bad = |error: png::DecodingError| Error::format(WHAT, format!("its PNG data cannot be read: {error}"));
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(bad)?;
    let info = reader.info();
    if [info.width, info.height].contains(&0) || info.width > LARGEST_SIDE || info.height > LARGEST_SIDE {
        return Err(Error::format(WHAT, format!("a picture of {} by {} is not believable", info.width, info.height)));
    }
    let size = reader.output_buffer_size().ok_or_else(|| Error::format(WHAT, "its PNG data is too large"))?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels).map_err(bad)?;
    pixels.truncate(frame.buffer_size());

    let expected = frame.width as usize * frame.height as usize * 4;
    let rgba = match frame.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(expected);
            for &[r, g, b] in pixels.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(expected);
            for &[gray, alpha] in pixels.as_chunks::<2>().0 {
                out.extend_from_slice(&[gray, gray, gray, alpha]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(expected);
            for &gray in &pixels {
                out.extend_from_slice(&[gray, gray, gray, 255]);
            }
            out
        }
        png::ColorType::Indexed => return Err(Error::format(WHAT, "its PNG data kept a palette")),
    };
    if rgba.len() != expected {
        return Err(Error::format(WHAT, "its PNG data does not fit its size"));
    }
    Ok(Picture { width: frame.width, height: frame.height, rgba })
}

fn decode_bgra(texture: &Texture<'_>) -> Result<Picture> {
    let (tex_width, tex_height) = (texture.width as usize, texture.height as usize);
    let needed = tex_width * tex_height * 4;
    let start = texture.data.len().checked_sub(needed).ok_or_else(|| Error::format(WHAT, "there is too little pixel data"))?;
    let src = &texture.data[start..];
    let (out_width, out_height) = match texture.true_size {
        Some((w, h)) => ((w as usize).min(tex_width), (h as usize).min(tex_height)),
        None => (tex_width, tex_height),
    };
    let mut rgba = Vec::with_capacity(out_width * out_height * 4);
    let src_stride = tex_width * 4;
    let copy_bytes = out_width * 4;
    for y in 0..out_height {
        let row = &src[y * src_stride..y * src_stride + copy_bytes];
        for &[blue, green, red, alpha] in row.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[red, green, blue, alpha]);
        }
    }
    Ok(Picture { width: out_width as u32, height: out_height as u32, rgba })
}

fn decode_dxt5(texture: &Texture<'_>) -> Result<Picture> {
    let (tex_width, tex_height) = (texture.width as usize, texture.height as usize);
    let (blocks_wide, blocks_high) = (tex_width.div_ceil(4), tex_height.div_ceil(4));
    let needed = blocks_wide * blocks_high * 16;
    let start = texture.data.len().checked_sub(needed).ok_or_else(|| Error::format(WHAT, "there is too little pixel data"))?;
    let blocks = &texture.data[start..];

    let (out_width, out_height) = match texture.true_size {
        Some((w, h)) => ((w as usize).min(tex_width), (h as usize).min(tex_height)),
        None => (tex_width, tex_height),
    };
    let out_blocks_wide = out_width.div_ceil(4);
    let out_blocks_high = out_height.div_ceil(4);
    let row_stride = out_width * 4;
    let mut rgba = vec![0u8; out_height * row_stride];

    if texture.luma_chroma {
        for by in 0..out_blocks_high {
            let block_y = by * 4;
            let max_py = (out_height - block_y).min(4);
            let row_blocks = &blocks[by * blocks_wide * 16..];
            for bx in 0..out_blocks_wide {
                let block = &row_blocks[bx * 16..bx * 16 + 16];
                let block_x = bx * 4;
                let max_px = (out_width - block_x).min(4);
                let alphas = alpha_levels(block[0], block[1]);
                let mut alpha_bits = u64::from_le_bytes([block[2], block[3], block[4], block[5], block[6], block[7], 0, 0]);
                let colors = color_levels(u16::from_le_bytes([block[8], block[9]]), u16::from_le_bytes([block[10], block[11]]));
                let mut color_bits = u32::from_le_bytes([block[12], block[13], block[14], block[15]]);
                let deltas = colors.map(|[co, cg, scale_byte]| {
                    let recip = YCOCG_RECIP[(scale_byte >> 3) as usize];
                    let orange = div_ycocg(co as i32 - 128, recip);
                    let green = div_ycocg(cg as i32 - 128, recip);
                    [orange - green, green, -orange - green]
                });
                if max_px == 4 && max_py == 4 {
                    for py in 0..4 {
                        let dst_row = &mut rgba[(block_y + py) * row_stride + block_x * 4..][..16];
                        for px in 0..4 {
                            let [dr, dg, db] = deltas[(color_bits & 3) as usize];
                            let brightness = alphas[(alpha_bits & 7) as usize] as i32;
                            let dst = &mut dst_row[px * 4..px * 4 + 4];
                            dst[0] = (brightness + dr).clamp(0, 255) as u8;
                            dst[1] = (brightness + dg).clamp(0, 255) as u8;
                            dst[2] = (brightness + db).clamp(0, 255) as u8;
                            dst[3] = 255;
                            color_bits >>= 2;
                            alpha_bits >>= 3;
                        }
                    }
                } else {
                    let skip_px = 4 - max_px;
                    for py in 0..max_py {
                        let dst_row = &mut rgba[(block_y + py) * row_stride + block_x * 4..][..max_px * 4];
                        for px in 0..max_px {
                            let [dr, dg, db] = deltas[(color_bits & 3) as usize];
                            let brightness = alphas[(alpha_bits & 7) as usize] as i32;
                            let dst = &mut dst_row[px * 4..px * 4 + 4];
                            dst[0] = (brightness + dr).clamp(0, 255) as u8;
                            dst[1] = (brightness + dg).clamp(0, 255) as u8;
                            dst[2] = (brightness + db).clamp(0, 255) as u8;
                            dst[3] = 255;
                            color_bits >>= 2;
                            alpha_bits >>= 3;
                        }
                        color_bits >>= skip_px * 2;
                        alpha_bits >>= skip_px * 3;
                    }
                }
            }
        }
    } else {
        for by in 0..out_blocks_high {
            let block_y = by * 4;
            let max_py = (out_height - block_y).min(4);
            let row_blocks = &blocks[by * blocks_wide * 16..];
            for bx in 0..out_blocks_wide {
                let block = &row_blocks[bx * 16..bx * 16 + 16];
                let block_x = bx * 4;
                let max_px = (out_width - block_x).min(4);
                let alphas = alpha_levels(block[0], block[1]);
                let mut alpha_bits = u64::from_le_bytes([block[2], block[3], block[4], block[5], block[6], block[7], 0, 0]);
                let colors = color_levels(u16::from_le_bytes([block[8], block[9]]), u16::from_le_bytes([block[10], block[11]]));
                let mut color_bits = u32::from_le_bytes([block[12], block[13], block[14], block[15]]);
                if max_px == 4 && max_py == 4 {
                    for py in 0..4 {
                        let dst_row = &mut rgba[(block_y + py) * row_stride + block_x * 4..][..16];
                        for px in 0..4 {
                            let [red, green, blue] = colors[(color_bits & 3) as usize];
                            let alpha = alphas[(alpha_bits & 7) as usize];
                            dst_row[px * 4..px * 4 + 4].copy_from_slice(&[red, green, blue, alpha]);
                            color_bits >>= 2;
                            alpha_bits >>= 3;
                        }
                    }
                } else {
                    let skip_px = 4 - max_px;
                    for py in 0..max_py {
                        let dst_row = &mut rgba[(block_y + py) * row_stride + block_x * 4..][..max_px * 4];
                        for px in 0..max_px {
                            let [red, green, blue] = colors[(color_bits & 3) as usize];
                            let alpha = alphas[(alpha_bits & 7) as usize];
                            dst_row[px * 4..px * 4 + 4].copy_from_slice(&[red, green, blue, alpha]);
                            color_bits >>= 2;
                            alpha_bits >>= 3;
                        }
                        color_bits >>= skip_px * 2;
                        alpha_bits >>= skip_px * 3;
                    }
                }
            }
        }
    }
    Ok(Picture { width: out_width as u32, height: out_height as u32, rgba })
}

fn alpha_levels(first: u8, second: u8) -> [u8; 8] {
    let (a, b) = (first as u32, second as u32);
    let mut levels = [first, second, 0, 0, 0, 0, 0, 255];
    if first > second {
        for step in 1..7 {
            levels[step as usize + 1] = (((7 - step) * a + step * b) / 7) as u8;
        }
    } else {
        for step in 1..5 {
            levels[step as usize + 1] = (((5 - step) * a + step * b) / 5) as u8;
        }
    }
    levels
}

fn color_levels(first: u16, second: u16) -> [[u8; 3]; 4] {
    let unpack = |packed: u16| {
        let (red, green, blue) = ((packed >> 11) & 31, (packed >> 5) & 63, packed & 31);
        [((red << 3) | (red >> 2)) as u8, ((green << 2) | (green >> 4)) as u8, ((blue << 3) | (blue >> 2)) as u8]
    };
    let (a, b) = (unpack(first), unpack(second));
    let mix = |near: [u8; 3], far: [u8; 3]| [0, 1, 2].map(|i| ((2 * near[i] as u32 + far[i] as u32) / 3) as u8);
    [a, b, mix(a, b), mix(b, a)]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn texture_file(width: u16, height: u16, format: u8, data: &[u8]) -> Vec<u8> {
        texture_file_with(width, height, format, None, b"", data)
    }

    fn texture_file_sized(width: u16, height: u16, format: u8, true_size: Option<(u16, u16)>, data: &[u8]) -> Vec<u8> {
        texture_file_with(width, height, format, true_size, b"", data)
    }

    fn texture_file_with(width: u16, height: u16, format: u8, true_size: Option<(u16, u16)>, notes: &[u8], data: &[u8]) -> Vec<u8> {
        let mut header = vec![0u8; 40];
        header[0..2].copy_from_slice(&1u16.to_le_bytes());
        header[20..22].copy_from_slice(&width.to_le_bytes());
        header[22..24].copy_from_slice(&height.to_le_bytes());
        header[24..26].copy_from_slice(&1u16.to_le_bytes());
        header[26] = format;
        header[27] = 1;
        if let Some((true_width, true_height)) = true_size {
            header[32..36].copy_from_slice(&8u32.to_le_bytes());
            header[36..40].copy_from_slice(&1u32.to_le_bytes());
            header.extend_from_slice(&3u32.to_le_bytes());
            header.extend_from_slice(&8u32.to_le_bytes());
            header.extend_from_slice(&6u32.to_le_bytes());
            header.extend_from_slice(&0u16.to_le_bytes());
            header.extend_from_slice(&true_width.to_le_bytes());
            header.extend_from_slice(&true_height.to_le_bytes());
        }

        let mut file = Vec::new();
        file.extend_from_slice(&((28 + header.len() + notes.len()) as u32).to_le_bytes());
        file.extend_from_slice(&12u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&8u32.to_le_bytes());
        file.extend_from_slice(&1u32.to_le_bytes());
        file.extend_from_slice(b"DATA");
        file.extend_from_slice(&8u32.to_le_bytes());
        file.extend_from_slice(&(header.len() as u32).to_le_bytes());
        file.extend_from_slice(&header);
        file.extend_from_slice(notes);
        file.extend_from_slice(data);
        file
    }

    pub(crate) fn png_texture(width: u16, height: u16, color: [u8; 4]) -> Vec<u8> {
        let picture = Picture { width: width as u32, height: height as u32, rgba: color.repeat(width as usize * height as usize) };
        texture_file(width, height, 16, &picture.to_png())
    }

    #[test]
    fn names_the_archive_path_of_a_picture() {
        assert_eq!(archive_path("econ/items/axe/x"), "panorama/images/econ/items/axe/x_png.vtex_c");
    }

    #[test]
    fn reads_a_picture_stored_as_png() {
        let picture = Picture { width: 2, height: 2, rgba: vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 9, 8, 7, 6] };
        for format in FORMAT_PNG {
            let file = texture_file(2, 2, format, &picture.to_png());
            let texture = read_texture(&file).unwrap();
            assert_eq!((texture.width, texture.height, texture.format), (2, 2, format));
            assert!(texture.data.starts_with(&[0x89, b'P', b'N', b'G']));
            assert_eq!(decode(&file).unwrap(), picture);
        }
    }

    #[test]
    fn png_without_opacity_or_color_becomes_four_bytes_a_pixel() {
        let encode = |color: png::ColorType, pixels: &[u8]| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, 2, 1);
            encoder.set_color(color);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(pixels).unwrap();
            writer.finish().unwrap();
            out
        };
        let rgb = decode(&texture_file(2, 1, 16, &encode(png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]))).unwrap();
        assert_eq!(rgb.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
        let gray = decode(&texture_file(2, 1, 16, &encode(png::ColorType::Grayscale, &[7, 9]))).unwrap();
        assert_eq!(gray.rgba, [7, 7, 7, 255, 9, 9, 9, 255]);
        let gray_alpha = decode(&texture_file(2, 1, 16, &encode(png::ColorType::GrayscaleAlpha, &[7, 1, 9, 2]))).unwrap();
        assert_eq!(gray_alpha.rgba, [7, 7, 7, 1, 9, 9, 9, 2]);
    }

    #[test]
    fn reads_a_picture_stored_as_dxt5_blocks() {
        let alpha_bits: u64 = 1 << 3 | 2 << 6;
        let color_bits: u32 = 1 << 2 | 2 << 4 | 3 << 6;
        let mut block = vec![255, 0];
        block.extend_from_slice(&alpha_bits.to_le_bytes()[..6]);
        block.extend_from_slice(&0xF800u16.to_le_bytes());
        block.extend_from_slice(&0x001Fu16.to_le_bytes());
        block.extend_from_slice(&color_bits.to_le_bytes());

        let picture = decode(&texture_file(4, 4, FORMAT_DXT5, &block)).unwrap();
        assert_eq!((picture.width, picture.height), (4, 4));
        assert_eq!(picture.rgba[0..4], [255, 0, 0, 255], "color 0, full opacity");
        assert_eq!(picture.rgba[4..8], [0, 0, 255, 0], "color 1, no opacity");
        assert_eq!(picture.rgba[8..12], [170, 0, 85, 218], "two thirds red, 6/7 opacity");
        assert_eq!(picture.rgba[12..16], [85, 0, 170, 255], "two thirds blue");
        assert_eq!(picture.rgba[16..20], [255, 0, 0, 255], "the second row starts with color 0");

        let two_blocks = [vec![0u8; 16], block.clone(), block].concat();
        let narrow = decode(&texture_file(6, 3, FORMAT_DXT5, &two_blocks)).unwrap();
        assert_eq!(narrow.rgba.len(), 6 * 3 * 4);
        assert_eq!(narrow.rgba[0..4], [255, 0, 0, 255]);
        assert_eq!(narrow.rgba[16..20], [255, 0, 0, 255], "the fifth pixel is the second block's first");
        assert_eq!(narrow.rgba[20..24], [0, 0, 255, 0]);
    }

    #[test]
    fn reads_a_picture_stored_as_plain_bgra() {
        let file = texture_file(2, 1, FORMAT_BGRA, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(decode(&file).unwrap().rgba, [3, 2, 1, 4, 7, 6, 5, 8]);
        assert!(decode(&texture_file(2, 2, FORMAT_BGRA, &[0; 8])).is_err(), "too little data");
    }

    #[test]
    fn a_padded_texture_gives_only_the_picture_inside_it() {
        let data: Vec<u8> = (0..32).collect();
        let file = texture_file_sized(4, 2, FORMAT_BGRA, Some((3, 1)), &data);
        let texture = read_texture(&file).unwrap();
        assert_eq!((texture.width, texture.height, texture.true_size), (4, 2, Some((3, 1))));
        let picture = decode(&file).unwrap();
        assert_eq!((picture.width, picture.height), (3, 1));
        assert_eq!(picture.rgba, [2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11]);

        for odd in [(4, 2), (5, 2), (0, 1)] {
            let file = texture_file_sized(4, 2, FORMAT_BGRA, Some(odd), &data);
            assert_eq!(read_texture(&file).unwrap().true_size, None, "{odd:?}");
            assert_eq!(decode(&file).unwrap().rgba.len(), 32);
        }
    }

    #[test]
    fn pictures_are_made_smaller_by_averaging() {
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        let halves = Picture { width: 4, height: 2, rgba: [red, red, blue, blue, red, red, blue, blue].concat() };
        let small = halves.fit_within(2, 2);
        assert_eq!((small.width, small.height), (2, 1));
        assert_eq!(small.rgba, [255, 0, 0, 255, 0, 0, 255, 255]);

        let corner = Picture { width: 2, height: 2, rgba: [[255, 255, 255, 255], [0; 4], [0; 4], [0; 4]].concat() };
        assert_eq!(corner.fit_within(1, 1).rgba, [255, 255, 255, 63]);

        let fits = Picture { width: 2, height: 2, rgba: vec![9; 16] };
        assert_eq!(fits.clone().fit_within(2, 5), fits);
        let tall = Picture { width: 112, height: 170, rgba: vec![7; 112 * 170 * 4] }.fit_within(128, 128);
        assert_eq!((tall.width, tall.height), (84, 128));
        assert!(tall.rgba.iter().all(|&byte| byte == 7));
        let wide = Picture { width: 1920, height: 1080, rgba: vec![7; 1920 * 1080 * 4] }.fit_within(256, 256);
        assert_eq!((wide.width, wide.height, wide.rgba.len()), (256, 144, 256 * 144 * 4));
        let sliver = Picture { width: 1000, height: 2, rgba: vec![7; 8000] }.fit_within(10, 0);
        assert_eq!((sliver.width, sliver.height), (10, 1), "never smaller than one pixel");
    }

    #[test]
    fn brightness_and_color_differences_become_red_green_and_blue() {
        let block = |scale_bits: u16| {
            let color = (18u16 << 11) | (27 << 5) | scale_bits;
            let mut block = vec![100, 100, 0, 0, 0, 0, 0, 0];
            block.extend_from_slice(&color.to_le_bytes());
            block.extend_from_slice(&color.to_le_bytes());
            block.extend_from_slice(&0u32.to_le_bytes());
            block
        };
        let note = b"CompileTexture\0Texture Compiler Version Image YCoCg Conversion\0";
        let decoded = |scale_bits: u16, notes: &[u8]| {
            let file = texture_file_with(4, 4, FORMAT_DXT5, None, notes, &block(scale_bits));
            (read_texture(&file).unwrap().luma_chroma, decode(&file).unwrap().rgba[..4].to_vec())
        };

        assert_eq!(decoded(0, note), (true, vec![139, 81, 99, 255]), "100 + 20 + 19, 100 - 19, 100 - 20 + 19");
        assert_eq!(decoded(1, note), (true, vec![119, 91, 99, 255]), "the differences are halved first");
        assert_eq!(decoded(0, b"CompileTexture\0Texture Compiler Version Mip None\0"), (false, vec![148, 109, 0, 100]), "stored plainly");
        assert!(decoded(0, b"Texture Compiler VersW\x01 YCoCg Conv`\x02").0);

        let png = Picture { width: 1, height: 1, rgba: vec![148, 109, 0, 100] };
        let file = texture_file_with(1, 1, 18, None, note, &png.to_png());
        assert_eq!(decode(&file).unwrap(), png);
    }

    #[test]
    fn opacity_levels_follow_the_two_rules() {
        assert_eq!(alpha_levels(255, 0), [255, 0, 218, 182, 145, 109, 72, 36]);
        assert_eq!(alpha_levels(0, 255), [0, 255, 51, 102, 153, 204, 0, 255]);
        assert_eq!(alpha_levels(10, 10), [10, 10, 10, 10, 10, 10, 0, 255]);
    }

    #[test]
    fn files_that_are_not_pictures_are_refused() {
        assert!(read_texture(b"").is_err());
        assert!(read_texture(&[0; 16]).is_err(), "no blocks");
        let good = png_texture(2, 2, [1, 2, 3, 4]);
        assert!(decode(&good).is_ok());
        assert!(read_texture(&good[..40]).is_err(), "cut short");
        assert!(decode(&texture_file(2, 2, 16, b"not a png")).is_err());
        assert!(decode(&texture_file(2, 2, 20, &[0; 64])).is_err(), "a format that is not read yet");
        assert!(decode(&texture_file(8, 8, FORMAT_DXT5, &[0; 16])).is_err(), "too little data");
        assert!(read_texture(&texture_file(0, 2, 16, b"")).is_err(), "no width");
        assert!(read_texture(&texture_file(9000, 2, 16, b"")).is_err(), "too wide");
        let mut huge_png = Picture { width: 1, height: 1, rgba: vec![0; 4] }.to_png();
        huge_png[16..20].copy_from_slice(&9000u32.to_be_bytes());
        huge_png[20..24].copy_from_slice(&9000u32.to_be_bytes());
        let crc = crate::hash::crc32(&huge_png[12..29]);
        huge_png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(read_texture(&texture_file(1, 1, 16, &huge_png)).is_ok());
        assert!(decode(&texture_file(1, 1, 16, &huge_png)).is_err(), "PNG header claims too large a picture");
    }

    #[test]
    fn mismatched_picture_buffer_does_not_panic() {
        let bad = Picture { width: 4, height: 4, rgba: vec![0; 8] };
        assert_eq!(bad.clone().fit_within(2, 2), bad);
        assert_eq!(bad.clone().top_left(2, 2), bad);
        assert!(bad.to_png().is_empty());

        let zero_wide = Picture { width: 0, height: 4, rgba: Vec::new() };
        assert_eq!(zero_wide.clone().top_left(0, 2), zero_wide);
        let zero_tall = Picture { width: 4, height: 0, rgba: Vec::new() };
        assert_eq!(zero_tall.clone().top_left(2, 0), zero_tall);
    }

    fn reference_dxt5(texture: &Texture<'_>) -> Picture {
        let (width, height) = (texture.width as usize, texture.height as usize);
        let (blocks_wide, blocks_high) = (width.div_ceil(4), height.div_ceil(4));
        let start = texture.data.len() - blocks_wide * blocks_high * 16;
        let blocks = &texture.data[start..];
        let mut rgba = vec![0u8; width * height * 4];
        for (index, block) in blocks.as_chunks::<16>().0.iter().enumerate() {
            let (block_x, block_y) = (index % blocks_wide * 4, index / blocks_wide * 4);
            let alphas = alpha_levels(block[0], block[1]);
            let alpha_bits = u64::from_le_bytes([block[2], block[3], block[4], block[5], block[6], block[7], 0, 0]);
            let colors = color_levels(u16::from_le_bytes([block[8], block[9]]), u16::from_le_bytes([block[10], block[11]]));
            let color_bits = u32::from_le_bytes([block[12], block[13], block[14], block[15]]);
            for pixel in 0..16 {
                let (x, y) = (block_x + pixel % 4, block_y + pixel / 4);
                if x >= width || y >= height {
                    continue;
                }
                let [red, green, blue] = colors[(color_bits >> (2 * pixel)) as usize & 3];
                let alpha = alphas[(alpha_bits >> (3 * pixel)) as usize & 7];
                rgba[(y * width + x) * 4..][..4].copy_from_slice(&[red, green, blue, alpha]);
            }
        }
        if texture.luma_chroma {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                let scale = (pixel[2] as i32 >> 3) + 1;
                let orange = (pixel[0] as i32 - 128) / scale;
                let green = (pixel[1] as i32 - 128) / scale;
                let brightness = pixel[3] as i32;
                let channel = |value: i32| value.clamp(0, 255) as u8;
                *pixel = [channel(brightness + orange - green), channel(brightness + green), channel(brightness - orange - green), 255];
            }
        }
        let picture = Picture { width: texture.width, height: texture.height, rgba };
        match texture.true_size {
            Some((w, h)) => picture.top_left(w, h),
            None => picture,
        }
    }

    fn reference_fit_within(picture: &Picture, width: u32, height: u32) -> Picture {
        let (width, height) = (width.max(1), height.max(1));
        if (picture.width <= width && picture.height <= height) || picture.width == 0 || picture.height == 0 || !picture.has_valid_buffer() {
            return picture.clone();
        }
        let (old_width, old_height) = (picture.width as u64, picture.height as u64);
        let by_width = width as u64 * old_height <= height as u64 * old_width;
        let (new_width, new_height) = if by_width {
            (width as u64, (old_height * width as u64 / old_width).max(1))
        } else {
            ((old_width * height as u64 / old_height).max(1), height as u64)
        };
        let mut rgba = Vec::with_capacity((new_width * new_height * 4) as usize);
        for y in 0..new_height {
            let top = (y * old_height / new_height) as usize;
            let bottom = (((y + 1) * old_height / new_height).max(top as u64 + 1)).min(old_height) as usize;
            for x in 0..new_width {
                let left = (x * old_width / new_width) as usize;
                let right = (((x + 1) * old_width / new_width).max(left as u64 + 1)).min(old_width) as usize;
                let (mut red, mut green, mut blue, mut alpha) = (0u64, 0u64, 0u64, 0u64);
                for sy in top..bottom {
                    for sx in left..right {
                        let p = &picture.rgba[(sy * old_width as usize + sx) * 4..][..4];
                        let opacity = p[3] as u64;
                        red += p[0] as u64 * opacity;
                        green += p[1] as u64 * opacity;
                        blue += p[2] as u64 * opacity;
                        alpha += opacity;
                    }
                }
                let count = ((bottom - top) * (right - left)) as u64;
                match alpha {
                    0 => rgba.extend_from_slice(&[0, 0, 0, 0]),
                    _ => rgba.extend_from_slice(&[(red / alpha) as u8, (green / alpha) as u8, (blue / alpha) as u8, (alpha / count) as u8]),
                }
            }
        }
        Picture { width: new_width as u32, height: new_height as u32, rgba }
    }

    #[test]
    fn fused_dxt5_ycocg_and_true_size_matches_the_unfused_path_bit_for_bit() {
        for scale in 1..=32i32 {
            let recip = YCOCG_RECIP[(scale - 1) as usize];
            for byte in 0..=255i32 {
                let diff = byte - 128;
                assert_eq!(div_ycocg(diff, recip), diff / scale, "diff={diff} scale={scale}");
            }
        }

        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let mut next_byte = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 56) as u8
        };
        let note = b"Texture Compiler Version Image YCoCg Conversion\0";
        for (w, h, true_size) in [(16u16, 16u16, None), (16, 16, Some((11u16, 9u16))), (13, 10, Some((7, 6))), (8, 8, Some((5, 8))), (7, 5, None)] {
            let blocks_len = (w as usize).div_ceil(4) * (h as usize).div_ceil(4) * 16;
            let mut data: Vec<u8> = (0..16 + blocks_len).map(|_| next_byte()).collect();
            for (i, chunk) in data[16..].as_chunks_mut::<16>().0.iter_mut().enumerate() {
                if i % 2 == 0 {
                    chunk[0] = 240;
                    chunk[1] = 20;
                } else {
                    chunk[0] = 30;
                    chunk[1] = 210;
                }
                let scale_bits = (i as u16) & 31;
                let c0 = (((i * 7) as u16 & 31) << 11) | (((i * 13) as u16 & 63) << 5) | scale_bits;
                let c1 = (((i * 11 + 5) as u16 & 31) << 11) | (((i * 19 + 3) as u16 & 63) << 5) | ((31 - scale_bits) & 31);
                chunk[8..10].copy_from_slice(&c0.to_le_bytes());
                chunk[10..12].copy_from_slice(&c1.to_le_bytes());
            }
            for notes in [note.as_slice(), b"Mip None\0".as_slice()] {
                let file = texture_file_with(w, h, FORMAT_DXT5, true_size, notes, &data);
                let texture = read_texture(&file).unwrap();
                let fast = decode(&file).unwrap();
                let expected = reference_dxt5(&texture);
                assert_eq!(fast, expected, "size=({w},{h}) true_size={true_size:?} ycocg={}", texture.luma_chroma);
            }
        }
    }

    #[test]
    fn fast_fit_within_matches_the_reference_box_filter_across_opaque_alpha_and_large_boxes() {
        let mut seed = 0xCAFE_BABE_DEAD_BEEFu64;
        let mut next_byte = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 56) as u8
        };

        let opaque = Picture {
            width: 97,
            height: 73,
            rgba: (0..97 * 73).flat_map(|_| [next_byte(), next_byte(), next_byte(), 255]).collect(),
        };
        for (tw, th) in [(32, 32), (17, 29), (1, 1), (96, 73), (97, 72)] {
            assert_eq!(opaque.clone().fit_within(tw, th), reference_fit_within(&opaque, tw, th), "opaque ({tw},{th})");
        }

        let mut mixed_rgba = Vec::with_capacity(83 * 61 * 4);
        for y in 0..61 {
            for x in 0..83 {
                let alpha = match (x / 10 + y / 10) % 3 {
                    0 => 0,
                    1 => 255,
                    _ => next_byte(),
                };
                mixed_rgba.extend_from_slice(&[next_byte(), next_byte(), next_byte(), alpha]);
            }
        }
        let mixed = Picture { width: 83, height: 61, rgba: mixed_rgba };
        for (tw, th) in [(25, 25), (13, 11), (1, 1), (40, 20)] {
            assert_eq!(mixed.clone().fit_within(tw, th), reference_fit_within(&mixed, tw, th), "mixed ({tw},{th})");
        }

        let huge = Picture {
            width: 128,
            height: 64,
            rgba: (0..128 * 64).flat_map(|_| [next_byte(), next_byte(), next_byte(), next_byte()]).collect(),
        };
        assert_eq!(huge.clone().fit_within(1, 1), reference_fit_within(&huge, 1, 1), "large box fallback");
    }

    #[test]
    fn top_left_crops_in_place_without_reallocating() {
        let make = |w: u32, h: u32| -> Picture {
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    rgba.extend_from_slice(&[x as u8, y as u8, (x + y) as u8, 255]);
                }
            }
            Picture { width: w, height: h, rgba }
        };
        let expected_crop = |src: &Picture, cw: u32, ch: u32| -> Picture {
            let (cw, ch) = (cw.min(src.width), ch.min(src.height));
            let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
            for y in 0..ch as usize {
                let row = y * src.width as usize * 4;
                rgba.extend_from_slice(&src.rgba[row..row + cw as usize * 4]);
            }
            Picture { width: cw, height: ch, rgba }
        };

        for (cw, ch) in [(2, 3), (5, 4), (6, 2), (6, 5), (10, 10), (0, 3), (3, 0)] {
            let pic = make(6, 5);
            let orig_ptr = pic.rgba.as_ptr();
            let want = expected_crop(&pic, cw, ch);
            let got = pic.top_left(cw, ch);
            assert_eq!(got, want, "crop ({cw},{ch})");
            assert_eq!(got.rgba.as_ptr(), orig_ptr, "crop ({cw},{ch}) must reuse existing RGBA buffer");
        }
    }
}
