//! Export a finished Vulkan frame to GDK using a single-plane DRM image.
//! The queue releases ownership to the compositor before the fd is delivered.
use super::Renderer;
use anyhow::{Context, Result, ensure};
use ash::{ext, khr, vk};
use std::os::fd::{FromRawFd, OwnedFd};
use wgpu::hal::api::Vulkan;

pub const FOURCC: u32 = u32::from_le_bytes(*b"AB24");
const FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const HANDLE: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

pub struct Dmabuf {
    pub fd: OwnedFd,
    pub width: u32,
    pub height: u32,
    pub modifier: u64,
    pub stride: u32,
    pub offset: u32,
}

pub(super) fn open_device(adapter: &wgpu::Adapter) -> Option<(wgpu::Device, wgpu::Queue)> {
    let feature = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    if !adapter.features().contains(feature) {
        return None;
    }
    let desc = wgpu::DeviceDescriptor {
        required_features: feature,
        ..Default::default()
    };
    // The extra queue family is used when handing an image to EGL or another driver.
    // The standard device request below remains available on other adapters.
    unsafe {
        let raw = adapter.as_hal::<Vulkan>()?;
        if !raw
            .physical_device_capabilities()
            .supports_extension(ext::queue_family_foreign::NAME)
        {
            return None;
        }
        let device = raw
            .open_with_callback(
                feature,
                &desc.required_limits,
                &desc.memory_hints,
                Some(Box::new(|args| {
                    if !args.extensions.contains(&ext::queue_family_foreign::NAME) {
                        args.extensions.push(ext::queue_family_foreign::NAME);
                    }
                })),
            )
            .ok()?;
        drop(raw);
        adapter.create_device_from_hal::<Vulkan>(device, &desc).ok()
    }
}

// The allocation and image are destroyed in the reverse order of acquisition.
// A successfully exported fd retains its own reference to the underlying storage.
struct Allocation<'a> {
    raw: &'a ash::Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
}
impl Drop for Allocation<'_> {
    fn drop(&mut self) {
        unsafe {
            self.raw.destroy_image(self.image, None);
            self.raw.free_memory(self.memory, None);
        }
    }
}

fn exportable(instance: &ash::Instance, physical: vk::PhysicalDevice, modifier: u64) -> bool {
    let mut drm = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
        .drm_format_modifier(modifier)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let mut handle = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(HANDLE);
    let request = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(FORMAT)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::TRANSFER_DST)
        .push_next(&mut drm)
        .push_next(&mut handle);
    let mut external = vk::ExternalImageFormatProperties::default();
    let mut properties = vk::ImageFormatProperties2::default().push_next(&mut external);
    unsafe {
        instance.get_physical_device_image_format_properties2(physical, &request, &mut properties)
    }
    .is_ok()
        && external
            .external_memory_properties
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
}

impl Renderer {
    pub fn dmabuf_modifiers(&self, display: &[u64]) -> Result<Vec<u64>> {
        ensure!(
            self.device
                .features()
                .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF),
            "GPU texture export unavailable"
        );
        let hal = unsafe { self.device.as_hal::<Vulkan>() }.context("Requires Vulkan")?;
        let instance = hal.shared_instance().raw_instance();
        let physical = hal.raw_physical_device();
        let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
        unsafe {
            instance.get_physical_device_format_properties2(
                physical,
                FORMAT,
                &mut vk::FormatProperties2::default().push_next(&mut list),
            );
        }
        let mut formats = vec![
            vk::DrmFormatModifierPropertiesEXT::default();
            list.drm_format_modifier_count as usize
        ];
        let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
            .drm_format_modifier_properties(&mut formats);
        unsafe {
            instance.get_physical_device_format_properties2(
                physical,
                FORMAT,
                &mut vk::FormatProperties2::default().push_next(&mut list),
            );
        }
        let modifiers: Vec<_> = formats
            .iter()
            .filter(|f| {
                f.drm_format_modifier_plane_count == 1
                    && f.drm_format_modifier_tiling_features
                        .contains(vk::FormatFeatureFlags::TRANSFER_DST)
                    && display.contains(&f.drm_format_modifier)
                    && exportable(instance, physical, f.drm_format_modifier)
            })
            .map(|f| f.drm_format_modifier)
            .collect();
        ensure!(!modifiers.is_empty(), "No shared single-plane DRM modifier");
        Ok(modifiers)
    }

    pub fn export_dmabuf(&self, modifiers: &[u64]) -> Result<Dmabuf> {
        let source = self.output.as_ref().context("No finished frame")?;
        let width = source.width();
        let height = source.height();
        let extent = vk::Extent3D {
            width,
            height,
            depth: 1,
        };
        let device = unsafe { self.device.as_hal::<Vulkan>() }.context("Requires Vulkan")?;
        let raw = device.raw_device();
        let instance = device.shared_instance().raw_instance();
        let mut drm =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(modifiers);
        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(HANDLE);
        let desc = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(extent)
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .push_next(&mut drm)
            .push_next(&mut external);
        // Keep the source and Vulkan device alive through submission and completion.
        unsafe {
            let image = raw.create_image(&desc, None)?;
            let mut allocation = Allocation {
                raw,
                image,
                memory: vk::DeviceMemory::null(),
            };
            let requirements = raw.get_image_memory_requirements(image);
            let types =
                instance.get_physical_device_memory_properties(device.raw_physical_device());
            let memory_type = types
                .memory_types_as_slice()
                .iter()
                .enumerate()
                .filter(|(i, _)| (1u32 << i) & requirements.memory_type_bits != 0)
                .max_by_key(|(_, t)| {
                    t.property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .context("No memory for shared texture")?
                .0;
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
            let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(HANDLE);
            let info = vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type as u32)
                .push_next(&mut dedicated)
                .push_next(&mut export);
            allocation.memory = raw.allocate_memory(&info, None)?;
            raw.bind_image_memory(image, allocation.memory, 0)?;
            let mut chosen = vk::ImageDrmFormatModifierPropertiesEXT::default();
            ext::image_drm_format_modifier::Device::new(instance, raw)
                .get_image_drm_format_modifier_properties(image, &mut chosen)?;
            let layout = raw.get_image_subresource_layout(
                image,
                vk::ImageSubresource::default()
                    .aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT),
            );
            let stride = u32::try_from(layout.row_pitch)?;
            let offset = u32::try_from(layout.offset)?;
            let fd = OwnedFd::from_raw_fd(
                khr::external_memory_fd::Device::new(instance, raw).get_memory_fd(
                    &vk::MemoryGetFdInfoKHR::default()
                        .memory(allocation.memory)
                        .handle_type(HANDLE),
                )?,
            );
            let range = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1);
            let layers = vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1);
            let src = source
                .as_hal::<Vulkan>()
                .context("Missing source image")?
                .raw_handle();
            let mut transition = self.device.create_command_encoder(&Default::default());
            transition.transition_resources(
                std::iter::empty(),
                std::iter::once(wgpu::TextureTransition {
                    texture: source,
                    selector: None,
                    state: wgpu::TextureUses::COPY_SRC,
                }),
            );
            // wgpu tracks source layout in its own command buffer. The raw copy
            // follows it in the same submission, preserving queue ordering.
            let mut encoder = self.device.create_command_encoder(&Default::default());
            encoder.as_hal_mut::<Vulkan, _, _>(|encoder| -> Result<()> {
                let cmd = encoder
                    .context("Missing Vulkan command buffer")?
                    .raw_handle();
                let barrier = vk::ImageMemoryBarrier::default()
                    .image(image)
                    .subresource_range(range)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier],
                );
                raw.cmd_copy_image(
                    cmd,
                    src,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[vk::ImageCopy::default()
                        .src_subresource(layers)
                        .dst_subresource(layers)
                        .extent(extent)],
                );
                let release = vk::ImageMemoryBarrier::default()
                    .image(image)
                    .subresource_range(range)
                    .src_queue_family_index(device.queue_family_index())
                    .dst_queue_family_index(vk::QUEUE_FAMILY_FOREIGN_EXT)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE);
                raw.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[release],
                );
                Ok(())
            })?;
            let submission = self.queue.submit([transition.finish(), encoder.finish()]);
            self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })?;
            Ok(Dmabuf {
                fd,
                width,
                height,
                stride,
                offset,
                modifier: chosen.drm_format_modifier,
            })
        }
    }
}
