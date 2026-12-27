//! The word buffer of a region scene, its shared tables and its brick pool.

use crate::alloc::FreeList;
use crate::region_data::BRICK_WORDS;

/// The first size of the word buffer in words; it grows as needed.
const FIRST_WORDS: u32 = 1 << 16;

fn storage(device: &wgpu::Device, label: &str, words: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: u64::from(words) * 4,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Runs `make` and reports the card running out of memory instead of ending the program.
fn guarded<T>(device: &wgpu::Device, make: impl FnOnce() -> T) -> Result<T, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let made = make();
    match pollster::block_on(scope.pop()) {
        Some(_) => Err("the graphics card is out of memory".to_string()),
        None => Ok(made),
    }
}

/// The word buffer with its allocator.
pub(crate) struct Words {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub buffer: wgpu::Buffer,
    list: FreeList,
    /// The most words the device takes in one binding.
    limit: u32,
    /// Times the buffer was made anew because it was full.
    pub grown: u32,
}

impl Words {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Words {
        let limits = device.limits();
        let bytes = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        Words {
            device: device.clone(),
            queue: queue.clone(),
            buffer: storage(device, "region words", FIRST_WORDS),
            list: FreeList::new(FIRST_WORDS),
            limit: u32::try_from(bytes / 4).unwrap_or(u32::MAX),
            grown: 0,
        }
    }

    /// Lowers the most words the buffer grows to.
    pub fn limit_to(&mut self, words: u32) {
        self.limit = self.limit.min(words.max(self.list.capacity()));
    }

    /// The words in use and the size of the buffer.
    pub fn usage(&self) -> (u32, u32) {
        (
            self.list.capacity() - self.list.free_total(),
            self.list.capacity(),
        )
    }

    /// A block of `len` words, as [`Words::try_alloc`] gives it; no room is an error.
    pub fn alloc(&mut self, len: u32) -> Result<u32, String> {
        self.try_alloc(len)?.ok_or_else(|| self.full())
    }

    /// The error for a buffer that has no room.
    pub fn full(&self) -> String {
        let mib = self.limit >> 18;
        format!("the tables do not fit: more than {mib} MiB of words")
    }

    /// A block of `len` words; the buffer is made larger when it has no room, and its content
    /// copied on the GPU. `None` when it may not grow far enough.
    pub fn try_alloc(&mut self, len: u32) -> Result<Option<u32>, String> {
        if let Some(at) = self.list.alloc(len) {
            return Ok(Some(at));
        }
        let old = self.list.capacity();
        // The free words at the end and the new ones behind them make one stretch.
        let need = (old - self.list.free_at_end()).saturating_add(len);
        if need > self.limit {
            return Ok(None);
        }
        let new = old.saturating_mul(2).max(need).min(self.limit);
        let buffer = guarded(&self.device, || storage(&self.device, "region words", new))?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("region words"),
            });
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &buffer, 0, u64::from(old) * 4);
        self.queue.submit([encoder.finish()]);
        self.buffer = buffer;
        self.list.grow(new);
        self.grown += 1;
        Ok(self.list.alloc(len))
    }

    pub fn free(&mut self, at: u32, len: u32) {
        self.list.free(at, len);
    }

    pub fn write(&self, at: u32, words: &[u32]) {
        self.queue
            .write_buffer(&self.buffer, u64::from(at) * 4, bytemuck::cast_slice(words));
    }
}

/// A table all regions share: it only gets longer, and what is in it keeps its number.
pub(crate) struct SharedTable {
    /// What the buffer holds, kept for when the table has to move.
    pub data: Vec<u32>,
    pub at: u32,
    cap: u32,
    /// Times the table was moved to a larger block.
    pub moved: u32,
}

impl SharedTable {
    pub fn new(words: &mut Words, cap: u32) -> Result<SharedTable, String> {
        Ok(SharedTable {
            data: Vec::new(),
            at: words.alloc(cap)?,
            cap,
            moved: 0,
        })
    }

    /// The words the table has when `more` are appended.
    fn need(&self, more: usize) -> Result<u32, String> {
        u32::try_from(self.data.len() + more).map_err(|_| "the tables are too long".into())
    }

    /// Makes sure that `more` words can be appended; false when the buffer has no room.
    pub fn reserve(&mut self, words: &mut Words, more: usize) -> Result<bool, String> {
        let need = self.need(more)?;
        if need <= self.cap {
            return Ok(true);
        }
        let cap = need.max(self.cap.saturating_mul(2));
        let Some(at) = words.try_alloc(cap)? else {
            return Ok(false);
        };
        words.free(self.at, self.cap);
        (self.at, self.cap) = (at, cap);
        self.moved += 1;
        words.write(self.at, &self.data);
        Ok(true)
    }

    pub fn append(&mut self, words: &mut Words, more: &[u32]) -> Result<(), String> {
        let old = self.data.len();
        if !self.reserve(words, more.len())? {
            return Err(words.full());
        }
        self.data.extend_from_slice(more);
        words.write(self.at + old as u32, more);
        Ok(())
    }

    /// Lays `tables` anew in one block, with room for `more` words each, so that the holes their
    /// moves left are gone. Only for a buffer with no regions. False, with their sizes kept, when
    /// they are too large together.
    pub fn pack(
        words: &mut Words,
        tables: &mut [SharedTable],
        more: &[usize],
    ) -> Result<bool, String> {
        let (mut wide, mut exact) = (Vec::new(), Vec::new());
        for (t, &more) in tables.iter().zip(more) {
            let need = t.need(more)?;
            let grows = need > t.cap;
            wide.push(if grows {
                need.max(t.cap.saturating_mul(2))
            } else {
                t.cap
            });
            exact.push(need.max(t.cap));
        }
        let old: Vec<u32> = tables.iter().map(|t| t.cap).collect();
        for t in tables.iter() {
            words.free(t.at, t.cap);
        }
        let sum = |caps: &[u32]| caps.iter().fold(0u32, |s, &c| s.saturating_add(c));
        let (mut caps, mut fits) = (&wide, true);
        let mut at = words.try_alloc(sum(caps))?;
        if at.is_none() {
            caps = &exact;
            at = words.try_alloc(sum(caps))?;
        }
        if at.is_none() {
            // The old sizes fit, as they did with holes between them.
            (caps, fits) = (&old, false);
            at = words.try_alloc(sum(caps))?;
        }
        let mut at = at.ok_or_else(|| words.full())?;
        for (t, &cap) in tables.iter_mut().zip(caps) {
            (t.at, t.cap) = (at, cap);
            t.moved += 1;
            words.write(at, &t.data);
            at += cap;
        }
        Ok(fits)
    }
}

/// The bricks of all regions in at most 4 pages, made when a brick first lands in them.
pub(crate) struct Pool {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub pages: [wgpu::Buffer; 4],
    made: [bool; 4],
    pub page_shift: u32,
    list: FreeList,
}

impl Pool {
    /// A pool of at most `bytes` bytes of bricks.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, bytes: u64) -> Result<Pool, String> {
        let brick = BRICK_WORDS as u64 * 4;
        let bricks = usize::try_from(bytes / brick).map_err(|_| "the budget is too large")?;
        let page_shift = trace::page_shift(bricks)?;
        let limits = device.limits();
        let max = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let page = (brick << page_shift).min(bricks as u64 * brick);
        if page > max {
            return Err(trace::too_large(&format!(
                "a brick budget of {} MiB needs pages of {} MiB, the card takes {} MiB",
                bytes >> 20,
                page >> 20,
                max >> 20
            )));
        }
        // A small buffer stands in for each page that is not made yet.
        let stand_in = || storage(device, "no pool page", 4);
        Ok(Pool {
            device: device.clone(),
            queue: queue.clone(),
            pages: [stand_in(), stand_in(), stand_in(), stand_in()],
            made: [false; 4],
            page_shift,
            list: FreeList::new(bricks as u32),
        })
    }

    /// The bricks in use and the budget in bricks.
    pub fn usage(&self) -> (u32, u32) {
        (
            self.list.capacity() - self.list.free_total(),
            self.list.capacity(),
        )
    }

    /// The bytes of the pages that are made.
    pub fn page_bytes(&self) -> u64 {
        let pages = self.pages.iter().zip(self.made);
        pages.filter(|p| p.1).map(|p| p.0.size()).sum()
    }

    /// Runs of `count` bricks with their pages made; `None` when the budget has no room for them.
    pub fn alloc(&mut self, count: u32) -> Result<Option<Vec<(u32, u32)>>, String> {
        let Some(runs) = self.list.alloc_runs(count) else {
            return Ok(None);
        };
        for &(start, len) in &runs {
            for page in start >> self.page_shift..=(start + len - 1) >> self.page_shift {
                if let Err(e) = self.make_page(page) {
                    self.free(&runs);
                    return Err(e);
                }
            }
        }
        Ok(Some(runs))
    }

    fn make_page(&mut self, page: u32) -> Result<(), String> {
        let i = page as usize;
        if self.made[i] {
            return Ok(());
        }
        let first = page << self.page_shift;
        let bricks = (self.list.capacity() - first).min(1 << self.page_shift);
        self.pages[i] = guarded(&self.device, || {
            storage(&self.device, "pool page", bricks * BRICK_WORDS as u32)
        })?;
        self.made[i] = true;
        Ok(())
    }

    pub fn free(&mut self, runs: &[(u32, u32)]) {
        for &(start, len) in runs {
            self.list.free(start, len);
        }
    }

    /// Writes the cells of the bricks of `runs`, one run after the other from `words`.
    pub fn write(&self, runs: &[(u32, u32)], mut words: &[u32]) {
        let mask = (1u32 << self.page_shift) - 1;
        for &(start, len) in runs {
            let (mut brick, mut left) = (start, len);
            // Ends: `left` gets smaller every pass by at least one brick of the page.
            while left > 0 {
                let here = left.min(mask + 1 - (brick & mask));
                let (now, rest) = words.split_at(here as usize * BRICK_WORDS);
                self.queue.write_buffer(
                    &self.pages[(brick >> self.page_shift) as usize],
                    u64::from(brick & mask) * (BRICK_WORDS as u64 * 4),
                    bytemuck::cast_slice(now),
                );
                words = rest;
                brick += here;
                left -= here;
            }
        }
    }
}
