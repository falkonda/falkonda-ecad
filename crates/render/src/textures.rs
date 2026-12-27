//! Puts pictures on the graphics card.

use crate::card::extent;
use crate::picture::Level;
use ecad_project::Picture;
use std::sync::{Arc, Mutex, Weak};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuTile {
    pub center: [i32; 2],
    pub across: [f32; 2],
    pub down: [f32; 2],
    pub opacity: f32,
}

/// The pictures that are on the graphics card and still in use somewhere.
#[derive(Default)]
pub(crate) struct Textures(Mutex<Vec<(Weak<Picture>, wgpu::BindGroup)>>);

impl Textures {
    /// `None` if the picture cannot be shown.
    pub fn get(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        picture: &Arc<Picture>,
    ) -> Option<wgpu::BindGroup> {
        let mut known = self.0.lock().ok()?;
        known.retain(|(p, _)| p.strong_count() > 0);
        let same = |p: &Weak<Picture>| std::ptr::eq(p.as_ptr(), Arc::as_ptr(picture));
        if let Some((_, bind)) = known.iter().find(|(p, _)| same(p)) {
            return Some(bind.clone());
        }
        let mut level = Level::new(picture)?;
        let most = device.limits().max_texture_dimension_2d;
        while level.width.max(level.height) > most {
            level = level.half();
        }
        let count = level.width.max(level.height).ilog2() + 1;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: extent((level.width, level.height)),
            mip_level_count: count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        for mip_level in 0..count {
            if mip_level > 0 {
                level = level.half();
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { mip_level, ..texture.as_image_copy() },
                &level.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(level.width * 4),
                    rows_per_image: None,
                },
                extent((level.width, level.height)),
            );
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        known.push((Arc::downgrade(picture), bind.clone()));
        Some(bind)
    }
}

