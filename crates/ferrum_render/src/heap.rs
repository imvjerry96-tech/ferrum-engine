//! Memory on the graphics card for things that stay for many frames.

use std::{marker::PhantomData, ops::Range};

use bytemuck::Pod;
use wgpu::*;

/// One large buffer with room for many arrays. Shaders can read all of them
/// without switching between buffers.
pub(crate) struct Heap<T> {
    label: &'static str,
    buffer: Buffer,
    usage: BufferUsages,
    /// Unused stretches, in order. Neighbours are always joined.
    free: Vec<Range<u32>>,
    capacity: u32,
    item: PhantomData<T>,
}

impl<T: Pod> Heap<T> {
    pub fn new(device: &Device, label: &'static str, extra: BufferUsages) -> Self {
        let usage = BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC | extra;
        let capacity = 1024;
        let buffer = Self::allocate(device, label, usage, capacity);
        Self { label, buffer, usage, free: std::iter::once(0..capacity).collect(), capacity, item: PhantomData }
    }

    fn allocate(device: &Device, label: &str, usage: BufferUsages, capacity: u32) -> Buffer {
        let size = u64::from(capacity) * size_of::<T>() as u64;
        device.create_buffer(&BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    }

    /// Finds room for a number of items. The content is up to the caller.
    pub fn reserve(&mut self, device: &Device, queue: &Queue, count: u32) -> Range<u32> {
        if count == 0 {
            return 0..0;
        }
        if let Some(range) = take(&mut self.free, count) {
            return range;
        }
        let old = self.capacity;
        self.capacity = (old + old / 2).max(old + count);
        let larger = Self::allocate(device, self.label, self.usage, self.capacity);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &larger, 0, self.buffer.size());
        // Anything written so far lands in the old buffer before it is copied.
        queue.submit([encoder.finish()]);
        self.buffer = larger;
        give(&mut self.free, old..self.capacity);
        take(&mut self.free, count).expect("there is enough room now")
    }

    pub fn write(&self, queue: &Queue, at: u32, items: &[T]) {
        queue.write_buffer(&self.buffer, u64::from(at) * size_of::<T>() as u64, bytemuck::cast_slice(items));
    }

    pub fn insert(&mut self, device: &Device, queue: &Queue, items: &[T]) -> Range<u32> {
        let range = self.reserve(device, queue, items.len() as u32);
        self.write(queue, range.start, items);
        range
    }

    pub fn remove(&mut self, range: Range<u32>) {
        if !range.is_empty() {
            give(&mut self.free, range);
        }
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn bind(&self) -> BindingResource<'_> {
        self.buffer.as_entire_binding()
    }
}

/// Takes the smallest stretch that is large enough.
fn take(free: &mut Vec<Range<u32>>, count: u32) -> Option<Range<u32>> {
    let fits = free.iter().enumerate().filter(|(_, range)| range.len() as u32 >= count);
    let (index, _) = fits.min_by_key(|(_, range)| range.len())?;
    let start = free[index].start;
    free[index].start += count;
    if free[index].is_empty() {
        free.remove(index);
    }
    Some(start..start + count)
}

fn give(free: &mut Vec<Range<u32>>, range: Range<u32>) {
    let index = free.partition_point(|other| other.start < range.start);
    free.insert(index, range);
    if index + 1 < free.len() && free[index].end == free[index + 1].start {
        free[index].end = free.remove(index + 1).end;
    }
    if index > 0 && free[index - 1].end == free[index].start {
        free[index - 1].end = free.remove(index).end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_used_again_and_joined() {
        let mut free: Vec<Range<u32>> = std::iter::once(0..100).collect();
        let a = take(&mut free, 30).unwrap();
        let b = take(&mut free, 30).unwrap();
        let c = take(&mut free, 40).unwrap();
        assert_eq!((a.clone(), b.clone(), c.clone()), (0..30, 30..60, 60..100));
        assert!(free.is_empty() && take(&mut free, 1).is_none());
        give(&mut free, a);
        give(&mut free, c);
        assert_eq!(free, [0..30, 60..100]);
        assert_eq!(take(&mut free, 25), Some(0..25), "the smallest one that fits");
        give(&mut free, 0..25);
        give(&mut free, b);
        assert_eq!((free.len(), free[0].clone()), (1, 0..100));
    }
}
