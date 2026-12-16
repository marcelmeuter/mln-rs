use mln_gfx::gpu::{BufferUsage, Gpu};
use mln_gfx::shaders::bindings::{BlockBinding, PerBlock};

use crate::draw::buffer::Buffer;
use crate::draw::resources::Device;

/// Uniform and storage buffers by id, which their array owns: the owner of
/// the array drops the bindings made of a buffer that it replaces.
#[derive(Default)]
pub(crate) struct UniformBufferArray {
    buffers: PerBlock<Option<Buffer>>,
    /// Last bytes written to each uniform (non-storage) slot, so unchanged
    /// per-layer uniform blocks skip redundant GPU writes on moving frames.
    uniform_bytes: Vec<(BlockBinding, Vec<u8>)>,
    /// Failure epoch that `uniform_bytes` is valid for.
    write_failure_epoch: u64,
    epoch: u64,
}

impl UniformBufferArray {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A number for the array's buffers: 0 until one is made, and whenever
    /// one is made, replaced or lost to a failed write, one that no other
    /// array of its device has had. Bindings of the array's buffers made at
    /// one epoch bind them while it lasts.
    #[must_use]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The buffer `id`, if the array has one.
    pub(crate) fn get(&self, id: BlockBinding) -> Option<&Buffer> {
        self.buffers[id].as_ref()
    }

    /// Writes `data` to the uniform buffer `id`, first making one if there
    /// is none or `data` doesn't fit in it. Returns whether it replaced one,
    /// whose bindings the array's owner then drops.
    #[must_use]
    pub(crate) fn write_pod<T: bytemuck::Pod>(
        &mut self,
        gpu: &mut dyn Gpu,
        id: BlockBinding,
        data: &T,
        device: &mut Device,
    ) -> bool {
        self.write(gpu, id, bytemuck::bytes_of(data), false, device)
    }

    /// Writes `data`, the bytes of a block, to the uniform buffer `id`, as
    /// [`write_pod`](Self::write_pod) does.
    #[must_use]
    pub(crate) fn write_uniform(
        &mut self,
        gpu: &mut dyn Gpu,
        id: BlockBinding,
        data: &[u8],
        device: &mut Device,
    ) -> bool {
        self.write(gpu, id, data, false, device)
    }

    /// Writes `data` to the storage buffer `id`, as
    /// [`write_pod`](Self::write_pod) does.
    pub(crate) fn write_storage(
        &mut self,
        gpu: &mut dyn Gpu,
        id: BlockBinding,
        data: &[u8],
        device: &mut Device,
    ) -> bool {
        self.write(gpu, id, data, true, device)
    }

    fn write(&mut self, gpu: &mut dyn Gpu, id: BlockBinding, data: &[u8], storage: bool, device: &mut Device) -> bool {
        if !storage {
            let failure_epoch = device.write_failure_epoch();
            if self.write_failure_epoch != failure_epoch {
                self.uniform_bytes.clear();
                self.write_failure_epoch = failure_epoch;
            }
            if self.buffers[id].as_ref().is_some_and(|b| b.usage() == BufferUsage::Uniform && b.size() >= data.len())
                && self.uniform_bytes.iter().any(|(slot, bytes)| *slot == id && bytes.as_slice() == data)
            {
                return false;
            }
        }
        let slot = &mut self.buffers[id];
        let before = slot.as_ref().map(Buffer::id);
        let replaced = device.write_uniforms(gpu, slot, data, storage);
        if slot.as_ref().map(Buffer::id) != before {
            self.epoch = device.next_uniform_epoch();
        }
        if storage {
            self.uniform_bytes.retain(|(k, _)| *k != id);
        } else if !device.failed() && slot.is_some() {
            if let Some((_, bytes)) = self.uniform_bytes.iter_mut().find(|(k, _)| *k == id) {
                bytes.clear();
                bytes.extend_from_slice(data);
            } else {
                self.uniform_bytes.push((id, data.to_vec()));
            }
        } else {
            self.uniform_bytes.retain(|(k, _)| *k != id);
        }
        replaced
    }
}

#[cfg(test)]
mod tests {
    use mln_gfx::shaders::bindings::PAINT_PARAMS_ID;

    use super::*;
    use crate::tests::with_context;

    #[test]
    fn unchanged_uniform_writes_are_skipped_until_data_or_failure_changes() {
        with_context(|gpu, context| {
            let mut array = UniformBufferArray::new();
            let data = [1u8, 2, 3, 4, 5, 6, 7, 8];
            let changed = [9u8, 2, 3, 4, 5, 6, 7, 8];

            let _ = array.write_uniform(gpu, PAINT_PARAMS_ID, &data, context.device());
            assert_eq!(context.device().stats.num_uniform_updates, 1);

            // Identical write is skipped.
            let _ = array.write_uniform(gpu, PAINT_PARAMS_ID, &data, context.device());
            assert_eq!(context.device().stats.num_uniform_updates, 1);

            // Different bytes write again.
            let _ = array.write_uniform(gpu, PAINT_PARAMS_ID, &changed, context.device());
            assert_eq!(context.device().stats.num_uniform_updates, 2);

            // Invalidating after a failed submission forces a rewrite of the same bytes.
            context.write_dynamic_vertices_again();
            let _ = array.write_uniform(gpu, PAINT_PARAMS_ID, &changed, context.device());
            assert_eq!(context.device().stats.num_uniform_updates, 3);

            // Storage buffers are not deduplicated here.
            let _ = array.write_storage(gpu, PAINT_PARAMS_ID, &changed, context.device());
            let after_first_storage = context.device().stats.num_uniform_updates;
            let _ = array.write_storage(gpu, PAINT_PARAMS_ID, &changed, context.device());
            assert_eq!(context.device().stats.num_uniform_updates, after_first_storage + 1);
        });
    }
}
