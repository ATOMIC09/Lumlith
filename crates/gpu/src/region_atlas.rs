//! The atlas of a region scene: images are added at any time and never move.

/// One texture image, RGBA8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, rows from the top.
    pub rgba: Vec<u8>,
}

/// The first height of the texture; it doubles as images fill it.
const FIRST_HEIGHT: u32 = 32;
/// The width of the texture, which does not change.
const WIDTH: u32 = 1024;

/// A texture filled shelf by shelf.
pub(crate) struct ImageAtlas {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    size: [u32; 2],
    /// Where the next image goes on the current shelf, the shelf's top and its height.
    next: [u32; 2],
    shelf: u32,
    /// The place (x, y) of every image, in the order they were added.
    pub places: Vec<[u32; 2]>,
    /// Times the texture was made anew because it was full.
    pub grown: u32,
}

fn texture(device: &wgpu::Device, [width, height]: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("region atlas"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl ImageAtlas {
    pub fn new(device: &wgpu::Device) -> ImageAtlas {
        let width = WIDTH.min(device.limits().max_texture_dimension_2d);
        let size = [width, FIRST_HEIGHT];
        let texture = texture(device, size);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        ImageAtlas {
            texture,
            view,
            size,
            next: [0; 2],
            shelf: 0,
            places: Vec::new(),
            grown: 0,
        }
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Adds an image; its number is the next one.
    pub fn add(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &Image,
    ) -> Result<(), String> {
        let (w, h) = (image.width, image.height);
        if w == 0 || h == 0 || w > self.size[0] {
            return Err(format!("an image of {w} x {h} does not fit the atlas"));
        }
        if image.rgba.len() != w as usize * h as usize * 4 {
            return Err("the bytes of an image do not match its size".to_string());
        }
        let (mut x, mut y, mut shelf) = (self.next[0], self.next[1], self.shelf);
        if x + w > self.size[0] {
            (x, y, shelf) = (0, y + shelf, 0);
        }
        if y + h > self.size[1] {
            self.grow(device, queue, y + h)?;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..self.texture.as_image_copy()
            },
            &image.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.places.push([x, y]);
        self.next = [x + w, y];
        self.shelf = shelf.max(h);
        Ok(())
    }

    /// A taller texture with the images where they were.
    fn grow(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rows: u32,
    ) -> Result<(), String> {
        let max = device.limits().max_texture_dimension_2d;
        let height = rows.next_power_of_two().min(max);
        if height < rows {
            return Err(format!("the atlas would be taller than {max} pixels"));
        }
        let size = [self.size[0], height];
        let new = texture(device, size);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("region atlas"),
        });
        encoder.copy_texture_to_texture(
            self.texture.as_image_copy(),
            new.as_image_copy(),
            wgpu::Extent3d {
                width: self.size[0],
                height: self.size[1],
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        self.view = new.create_view(&wgpu::TextureViewDescriptor::default());
        self.texture = new;
        self.size = size;
        self.grown += 1;
        Ok(())
    }
}
