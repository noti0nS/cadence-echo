use bytemuck::{Pod, Zeroable};
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::EffectSite;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

use crate::state::{AppState, OrbPhase};

pub const ORB_MARK: u32 = 0xCA01;

const ORB_WGSL: &str = include_str!("../../../assets/shaders/orb_tone.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OrbUniforms {
    rect: [f32; 4],
    viewport: [f32; 2],
    time: f32,
    energy: f32,
    envelope: f32,
    rms: f32,
    state: u32,
    progress: f32,
    pitch: f32,
    scale: f32,
    clipped: f32,
    reduced: f32,
    srgb_blend: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

struct OrbPipeline {
    pipeline: wgpu::RenderPipeline,
}

struct GpuOrbRes {
    device_key: DeviceKey,
    uniform_buf: wgpu::Buffer,
    bind_group_layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    pipelines: HashMap<wgpu::TextureFormat, OrbPipeline>,
}

impl GpuOrbRes {
    fn new(device: &wgpu::Device, device_key: DeviceKey) -> Self {
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadence-orb-uniforms"),
            contents: bytemuck::bytes_of(&OrbUniforms::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence-orb-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadence-orb-bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        Self {
            device_key,
            uniform_buf,
            bind_group_layout,
            bind_group,
            pipelines: HashMap::new(),
        }
    }

    fn pipeline_for(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> &OrbPipeline {
        self.pipelines.entry(format).or_insert_with(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("cadence-orb-shader"),
                source: wgpu::ShaderSource::Wgsl(ORB_WGSL.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cadence-orb-pl"),
                bind_group_layouts: &[Some(&self.bind_group_layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cadence-orb-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            OrbPipeline { pipeline }
        })
    }
}

pub struct OrbCompositor {
    res: Option<GpuOrbRes>,
    smoothed_energy: f32,
    smoothed_env: f32,
    smoothed_rms: f32,
    last_t: Option<f64>,
    is_animating: bool,
}

impl Default for OrbCompositor {
    fn default() -> Self {
        Self {
            res: None,
            smoothed_energy: 0.10,
            smoothed_env: 0.0,
            smoothed_rms: 0.0,
            last_t: None,
            is_animating: true,
        }
    }
}

impl Compositor<AppState> for OrbCompositor {
    fn release_gpu(&mut self) {
        self.res = None;
    }

    fn animating(&self) -> bool {
        self.is_animating
    }

    fn render(&mut self, f: &mut Frame<'_, AppState>) {
        let device_key = f.device_key();
        if self
            .res
            .as_ref()
            .is_none_or(|r| r.device_key != device_key)
        {
            self.res = Some(GpuOrbRes::new(f.device, device_key));
        }

        let now = f.rt.t;
        let dt = self
            .last_t
            .map(|prev| (now - prev).clamp(0.0, 0.1) as f32)
            .unwrap_or(1.0 / 60.0);
        self.last_t = Some(now);

        let reduced = f.rt.reduced_motion;
        let phase = f.rt.state.orb.phase;

        // Result phase briefly settles slightly brighter for 600ms, then eases down.
        let mut target_energy = phase.target_energy();
        if phase == OrbPhase::Result {
            if let Some(settled) = f.rt.state.orb.result_settled_at {
                if now - settled < 0.6 {
                    target_energy = 0.28;
                }
            }
        }

        // Smooth energy (~0.35s critically-damped feel); 1-pole 0.22 follower for live audio.
        let energy_alpha = if reduced { 1.0 } else { (dt / 0.14).clamp(0.02, 1.0) };
        self.smoothed_energy += (target_energy - self.smoothed_energy) * energy_alpha;

        let raw_env = f.rt.state.orb.env.get().clamp(0.0, 1.0);
        let raw_rms = f.rt.state.orb.rms.get().clamp(0.0, 1.0);
        let raw_prog = f.rt.state.orb.progress.get().clamp(0.0, 1.0);
        let raw_clip = f.rt.state.orb.clipped.get();

        // Synthetic subtle demo envelope in headless scenes so static snapshots look alive.
        let (eff_env, eff_rms) = if f.rt.state.is_headless_scene {
            match phase {
                OrbPhase::Listening => (0.68, 0.0),
                OrbPhase::Speaking => (0.0, 0.72),
                _ => (raw_env, raw_rms),
            }
        } else {
            (raw_env, raw_rms)
        };

        if reduced || f.rt.state.is_headless_scene {
            self.smoothed_env = eff_env;
            self.smoothed_rms = eff_rms;
        } else {
            self.smoothed_env += (eff_env - self.smoothed_env) * 0.22;
            self.smoothed_rms += (eff_rms - self.smoothed_rms) * 0.22;
        }

        self.is_animating = !reduced
            && !f.rt.state.is_headless_scene
            && (phase != OrbPhase::Provisioning || raw_prog < 1.0);

        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(
            f.device,
            f.queue,
            &mut f.rt.text.atlas,
            &f.rt.instances,
            f.size,
        );

        let time_val = if reduced {
            1.2
        } else if f.rt.state.is_headless_scene {
            2.4
        } else {
            now as f32
        };

        let res = self.res.as_mut().unwrap();
        let energy = self.smoothed_energy;
        let envelope = self.smoothed_env;
        let rms = self.smoothed_rms;
        let state_u32 = phase as u32;

        // Pre-populate uniform buffer for the first orb slot before drawing UI pass.
        if let Some(slot) = f.rt.effect_slot(ORB_MARK) {
            let pitch = (slot.rect[2].min(slot.rect[3]) / 70.0).max(4.2 * slot.scale);
            let uniforms = OrbUniforms {
                rect: slot.rect,
                viewport: [f.size.0 as f32, f.size.1 as f32],
                time: time_val,
                energy,
                envelope,
                rms,
                state: state_u32,
                progress: raw_prog,
                pitch,
                scale: slot.scale,
                clipped: raw_clip,
                reduced: if reduced { 1.0 } else { 0.0 },
                srgb_blend: if f.ui.srgb_blend() { 1.0 } else { 0.0 },
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            };
            f.queue
                .write_buffer(&res.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        }

        let device = f.device;
        let queue = f.queue;
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site: &EffectSite<'_>| {
            if site.mark != ORB_MARK {
                return;
            }
            if site.in_layer {
                let rect = [
                    site.instance.rect[0] - site.origin[0],
                    site.instance.rect[1] - site.origin[1],
                    site.instance.rect[2],
                    site.instance.rect[3],
                ];
                let pitch = (rect[2].min(rect[3]) / 70.0).max(4.2 * site.scale);
                let uniforms = OrbUniforms {
                    rect,
                    viewport: [site.size[0] as f32, site.size[1] as f32],
                    time: time_val,
                    energy,
                    envelope,
                    rms,
                    state: state_u32,
                    progress: raw_prog,
                    pitch,
                    scale: site.scale,
                    clipped: raw_clip,
                    reduced: if reduced { 1.0 } else { 0.0 },
                    srgb_blend: if site.srgb_blend { 1.0 } else { 0.0 },
                    _pad0: 0.0,
                    _pad1: 0.0,
                    _pad2: 0.0,
                };
                queue.write_buffer(&res.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
            }
            let pipe = res.pipeline_for(device, site.format);
            pass.set_pipeline(&pipe.pipeline);
            pass.set_bind_group(0, &res.bind_group, &[]);
            pass.draw(0..6, 0..1);
        });
    }
}
