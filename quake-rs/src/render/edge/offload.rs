//! Owned cache hits for a second CPU without scoped threads. No pointer
//! into the active frame, BSP or LCD buffers crosses the CPU boundary.
use super::{Paint, SurfGrads, WorldDraw, span_cached};
use crate::render::PerspSpan;
use alloc::{sync::Arc, vec::Vec};

struct Texture {
    grads: SurfGrads,
    pixels: Arc<Vec<u8>>,
    w: usize,
    h: usize,
}

struct Run {
    x: u16,
    y: u16,
    width: u16,
    texture: u16,
}

/// A batch of opaque wall spans sampling immutable, already lit textures.
/// Its scratch storage returns to the producer after the worker finishes.
pub struct TextureBatch {
    textures: Vec<Option<Texture>>,
    runs: Vec<Run>,
    output: Vec<u8>,
    pixels: usize,
    persp: PerspSpan,
    complete: bool,
    next_share: u8,
}

/// Run the local callback once while another CPU renders the batch.
/// Return the same batch after rendering or None to request a local redraw.
pub type TextureWorker = fn(TextureBatch, &mut dyn FnMut()) -> Option<TextureBatch>;

impl TextureBatch {
    pub fn pixel_count(&self) -> usize {
        self.pixels
    }

    /// Select the worker's share of the next view's rows, from roughly
    /// half (128) to all (255, the default). The current batch is immutable
    /// in extent. Returning it preserves the setting across frames.
    pub fn set_next_share(&mut self, share: u8) {
        self.next_share = share.max(128);
    }

    /// The host may service interrupts, sensors or other short tasks between
    /// chunks. No locks are held here.
    pub fn render(&mut self, mut poll: impl FnMut()) {
        let mut offset = 0;
        for chunk in self.runs.chunks(8) {
            for run in chunk {
                let tex = self.textures[run.texture as usize].as_ref().unwrap();
                let end = offset + run.width as usize;
                span_cached(
                    &mut self.output[offset..end],
                    run.x as usize,
                    run.y as usize,
                    &tex.grads,
                    &tex.pixels,
                    tex.w,
                    tex.h,
                    self.persp,
                );
                offset = end;
            }
            poll();
        }
        self.complete = true;
    }

    pub(in crate::render) fn composite(&self, rows: &mut [u8], stride: usize) -> bool {
        if !self.complete {
            return false;
        }
        let mut offset = 0;
        // Adjacent cached surfaces share a contiguous output range. Copy it
        // once, also across row boundaries when the destination has no padding.
        let mut runs = self.runs.as_slice();
        while let Some((first, tail)) = runs.split_first() {
            let at = first.y as usize * stride + first.x as usize;
            let mut end = at + first.width as usize;
            runs = tail;
            while let Some((next, tail)) = runs.split_first() {
                if next.y as usize * stride + next.x as usize != end {
                    break;
                }
                end += next.width as usize;
                runs = tail;
            }
            let len = end - at;
            rows[at..end].copy_from_slice(&self.output[offset..offset + len]);
            offset += len;
        }
        true
    }

    pub(in crate::render) fn recycle(&mut self) {
        self.textures.clear();
        self.runs.clear();
        self.pixels = 0;
        self.complete = false;
    }
}

impl WorldDraw<'_> {
    pub(in crate::render) fn batch(&self, spare: &mut Option<TextureBatch>) -> Option<(TextureBatch, usize)> {
        if self.surfs.len() > 65536 || self.w > 65535 || self.rows.len() > 65536 {
            return None;
        }
        let b = spare.get_or_insert_with(|| TextureBatch {
            textures: Vec::new(),
            runs: Vec::new(),
            output: Vec::new(),
            pixels: 0,
            persp: self.persp,
            complete: false,
            next_share: u8::MAX,
        });
        b.persp = self.persp;
        b.textures.extend(self.surfs.iter().map(|s| {
            let Paint::Cached { grads, block, job: None } = &s.as_ref()?.paint else { return None };
            Some(Texture { grads: *grads, pixels: block.block.clone(), w: block.bw, h: block.bh })
        }));
        // Split between scanlines so neither core restarts interpolation
        // halfway through a span. The last row offset is a sentinel.
        let delegated_rows = (self.rows.len().saturating_sub(1) * usize::from(b.next_share) + 127) / 255;
        for (y, range) in self.rows.windows(2).take(delegated_rows).enumerate() {
            for sp in &self.spans[range[0] as usize..range[1] as usize] {
                if !b.textures.get(sp.surf as usize).is_some_and(Option::is_some) {
                    continue;
                }
                let x = sp.u.clamp(0, self.w as i32);
                let n = (sp.u + sp.count).clamp(0, self.w as i32) - x;
                if n > 0 {
                    b.runs.push(Run { x: x as u16, y: y as u16, width: n as u16, texture: sp.surf as u16 });
                    b.pixels += n as usize;
                }
            }
        }
        if b.pixels < 2048 {
            b.recycle();
            return None;
        }
        if b.output.len() < b.pixels {
            b.output.resize(b.pixels, 0);
        }
        spare.take().map(|batch| (batch, delegated_rows))
    }
}
