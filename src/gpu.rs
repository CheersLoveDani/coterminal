//! Which way the app draws: the graphics card can be reached through DirectX 12 or Vulkan, and
//! Windows can draw without it. When the card is lost the next start takes another way.
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
use eframe::wgpu::{Adapter, Backend, DeviceType, Surface};
use std::sync::Arc;

/// Passed to a copy started after the graphics card was lost: how often that has happened lately.
pub const LOST_ARG: &str = "--graphics-lost=";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Direct,
    Vulkan,
    /// No graphics card at all: slow, but nothing a driver does can stop it.
    Software,
}

/// DirectX is what Windows itself draws with, and has been lost less than Vulkan. A card can be
/// lost through no fault of either, so each gets a second go before giving up on it.
fn way(losses: usize) -> Way {
    match losses {
        0 | 2 => Way::Direct,
        1 | 3 => Way::Vulkan,
        _ => Way::Software,
    }
}

fn losses() -> usize {
    std::env::args().find_map(|a| a.strip_prefix(LOST_ARG)?.parse().ok()).unwrap_or(0)
}

/// How good a match an adapter is, best first; `None` if it is not one to use.
fn rank(way: Way, backend: Backend, kind: DeviceType) -> Option<u8> {
    let (direct, software) = (backend == Backend::Dx12, kind == DeviceType::Cpu);
    let card = match kind {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        DeviceType::VirtualGpu | DeviceType::Other => 2,
        DeviceType::Cpu => 3,
    };
    let miss = match way {
        Way::Direct => software as u8 * 2 + !direct as u8,
        Way::Vulkan => software as u8 * 2 + (backend != Backend::Vulkan) as u8,
        Way::Software => !software as u8 * 2 + !direct as u8,
    };
    // OpenGL is the last resort.
    Some(miss * 10 + card + if backend == Backend::Gl { 100 } else { 0 })
}

pub fn configure(config: &mut WgpuConfiguration) {
    // Asked for by hand, or a Mac, where there is only the one way.
    if !cfg!(windows) || std::env::var_os("WGPU_BACKEND").is_some() {
        return;
    }
    let way = way(losses());
    if let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        setup.native_adapter_selector = Some(Arc::new(move |adapters: &[Adapter], surface: Option<&Surface<'_>>| {
            adapters
                .iter()
                .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
                .filter_map(|a| {
                    let info = a.get_info();
                    Some((rank(way, info.backend, info.device_type)?, a))
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, a)| a.clone())
                .ok_or_else(|| "no graphics card or driver that can draw a window".to_string())
        }));
    }
}

/// The card and driver in use, for the crash log.
pub fn describe(adapter: &Adapter) -> String {
    let i = adapter.get_info();
    format!("{} through {:?}, driver {} {}", i.name, i.backend, i.driver, i.driver_info).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::{egui_wgpu, wgpu};

    #[test]
    fn a_lost_card_is_reached_another_way() {
        let adapters = [(Backend::Vulkan, DeviceType::DiscreteGpu), (Backend::Vulkan, DeviceType::IntegratedGpu), (Backend::Dx12, DeviceType::IntegratedGpu), (Backend::Dx12, DeviceType::DiscreteGpu), (Backend::Dx12, DeviceType::Cpu), (Backend::Gl, DeviceType::DiscreteGpu)];
        let pick = |losses, from: &[(Backend, DeviceType)]| *from.iter().min_by_key(|(b, d)| rank(way(losses), *b, *d)).unwrap();
        assert_eq!(pick(0, &adapters), (Backend::Dx12, DeviceType::DiscreteGpu));
        assert_eq!(pick(1, &adapters), (Backend::Vulkan, DeviceType::DiscreteGpu));
        assert_eq!(pick(4, &adapters), (Backend::Dx12, DeviceType::Cpu));
        assert_eq!(pick(0, &adapters[..2]), (Backend::Vulkan, DeviceType::DiscreteGpu), "Vulkan when DirectX 12 is missing");
    }

    /// Every way of drawing gives the same picture. Needs a graphics card.
    #[test]
    #[ignore = "needs a graphics card"]
    fn every_way_draws_the_same() {
        let (w, h) = (640u32, 400u32);
        let mut shots: Vec<(String, Vec<u8>)> = Vec::new();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::PRIMARY, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::PRIMARY));
        for a in &adapters {
            println!("{:?} {}", a.get_info().device_type, describe(a));
        }
        let ctx = egui::Context::default();
        crate::setup_style(&ctx);
        crate::theme::set(0, &ctx);
        // The same shapes and letters for each, so that only the way they are drawn differs.
        let (mut textures, mut jobs) = (Vec::new(), Vec::new());
        for _ in 0..3 {
            let input = egui::RawInput { time: Some(1.0), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, crate::theme::cur().bg);
                ui.label("The quick brown fox jumps over the lazy dog, 0123456789 {}[]()");
                ui.monospace("fn main() { println!(\"hello\"); } // ✔ ❯ ·");
                ui.colored_label(egui::Color32::from_rgb(215, 119, 87), "Coloured text at another weight");
                let _ = ui.button("A button");
                let rect = egui::Rect::from_min_size(egui::pos2(20.0, 160.0), egui::vec2(560.0, 200.0));
                ui.painter().rect_stroke(rect, 12, egui::Stroke::new(1.0, crate::theme::gray(0x44)), egui::StrokeKind::Inside);
                crate::theme::runner(ui.painter(), rect, 12, crate::theme::accent(), 1.3);
                crate::theme::blob(ui.painter(), egui::pos2(300.0, 260.0), 120.0, egui::Color32::LIGHT_BLUE, 0.3);
            });
            jobs = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
            for (id, deltas) in out.textures_delta.set.iter() {
                textures.extend(deltas.iter().map(|d| (*id, d.clone())));
            }
            out.textures_delta.clear();
        }
        for way in [Way::Vulkan, Way::Direct, Way::Software] {
            let adapter = adapters.iter().min_by_key(|a| rank(way, a.get_info().backend, a.get_info().device_type)).unwrap();
            let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
            let format = wgpu::TextureFormat::Bgra8Unorm;
            let mut renderer = egui_wgpu::Renderer::new(&device, format, Default::default());
            let target = device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
            let view = target.create_view(&Default::default());
            let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: 1.0 };
            let row = (w * 4).next_multiple_of(256);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            let mut took = 0.0;
            for k in 0..60 {
                let started = std::time::Instant::now();
                if k == 0 {
                    for (id, delta) in &textures {
                        renderer.update_texture(&device, &queue, *id, delta);
                    }
                }
                let mut encoder = device.create_command_encoder(&Default::default());
                let mut commands = renderer.update_buffers(&device, &queue, &mut encoder, &jobs, &screen);
                {
                    let attachment = wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { color_attachments: &[Some(attachment)], ..Default::default() }).forget_lifetime();
                    renderer.render(&mut pass, &jobs, &screen);
                }
                if k == 59 {
                    encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, target.size());
                }
                commands.push(encoder.finish());
                queue.submit(commands);
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                took += started.elapsed().as_secs_f64() * 1000.0 / 60.0;
            }
            buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            println!("{way:?}: {} {took:.2} ms a frame", describe(adapter));
            shots.push((format!("{way:?}"), buffer.slice(..).get_mapped_range().unwrap().to_vec()));
        }
        if let Some(dir) = std::env::var_os("SHOTS") {
            for (name, shot) in &shots {
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.bgra")), shot).unwrap();
            }
        }
        assert!(shots[0].1.chunks(4).filter(|p| p[1] > 100).count() > 500, "something is drawn");
        for (name, shot) in &shots[1..] {
            let far = shot.iter().zip(&shots[0].1).filter(|(a, b)| a.abs_diff(**b) > 8).count();
            println!("{name}: {far} values differ from Vulkan, by up to {}", shot.iter().zip(&shots[0].1).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
            assert!(far < 400, "{name} draws something else: {far}");
        }
    }
}
