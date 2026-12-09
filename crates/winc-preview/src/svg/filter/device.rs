//! GPU 上的滤镜工作区。中间图像使用预乘 RGBA32Float，交还的纹理可用于后续原语。
use super::{Affine, Area, Composite, Filter, Input, Kind, Transfer, device_area};
use crate::svg::gpu::{GpuLayer, GpuSvg};
use std::{cell::RefCell, rc::Rc, sync::OnceLock};
use winc_gpu_platform::wgpu::{self, util::DeviceExt};

type Pool = Rc<RefCell<Vec<wgpu::TextureView>>>;

struct Slot {
    view: wgpu::TextureView,
    pool: Pool,
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.pool.borrow_mut().push(self.view.clone());
    }
}

#[derive(Clone)]
struct Image {
    slot: Rc<Slot>,
    linear: bool,
}

struct Graph<'a> {
    ctx: &'a mut GpuSvg,
    size: (u32, u32),
    pool: Pool,
    empty: wgpu::TextureView,
    unused: wgpu::Buffer,
    pipeline: &'static wgpu::ComputePipeline,
}

fn texture(device: &wgpu::Device, (width, height): (u32, u32)) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("SVG filter intermediate"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

impl<'a> Graph<'a> {
    fn new(ctx: &'a mut GpuSvg, area: Area) -> Self {
        // All SVG contexts use the same offscreen device.
        static PIPE: OnceLock<wgpu::ComputePipeline> = OnceLock::new();
        let device = &ctx.device;
        let pipeline = PIPE.get_or_init(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("SVG filter primitives"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("blend.wgsl"),
                        "\n",
                        include_str!("filters.wgsl")
                    )
                    .into(),
                ),
            });
            // textureLoad reads unfiltered RGBA32Float on every supported adapter.
            let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty,
                count: None,
            };
            let sampled = wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            };
            let storage = |read_only| wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            };
            let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    entry(0, sampled),
                    entry(1, sampled),
                    entry(
                        2,
                        wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: wgpu::TextureFormat::Rgba32Float,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                    ),
                    entry(3, storage(false)),
                    entry(4, storage(true)),
                ],
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&group],
                push_constant_ranges: &[],
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("SVG filter"),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some("apply_filter"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let empty = texture(device, (1, 1));
        let unused = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Self {
            ctx,
            pipeline,
            empty,
            unused,
            size: ((area.x1 - area.x0) as u32, (area.y1 - area.y0) as u32),
            pool: Default::default(),
        }
    }
    fn allocate(&self, linear: bool) -> Image {
        let view = self
            .pool
            .borrow_mut()
            .pop()
            .unwrap_or_else(|| texture(&self.ctx.device, self.size));
        Image {
            slot: Rc::new(Slot {
                view,
                pool: Rc::clone(&self.pool),
            }),
            linear,
        }
    }
    fn dispatch(
        &mut self,
        a: Option<&Image>,
        b: Option<&Image>,
        out: &wgpu::TextureView,
        packed: Option<&wgpu::Buffer>,
        args: &[f32],
    ) {
        self.ctx.before_pass();
        let device = &self.ctx.device;
        let settings = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("SVG filter parameters"),
            contents: bytemuck::cast_slice(args),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let view = wgpu::BindingResource::TextureView;
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                entry(0, view(a.map_or(&self.empty, |v| &v.slot.view))),
                entry(1, view(b.map_or(&self.empty, |v| &v.slot.view))),
                entry(2, view(out)),
                entry(3, packed.unwrap_or(&self.unused).as_entire_binding()),
                entry(4, settings.as_entire_binding()),
            ],
        });
        let mut pass = self.ctx.encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(self.size.0.div_ceil(8), self.size.1.div_ceil(8), 1);
    }
    fn pass(&mut self, a: Option<&Image>, b: Option<&Image>, args: &[f32], linear: bool) -> Image {
        let out = self.allocate(linear);
        self.dispatch(a, b, &out.slot.view, None, args);
        out
    }
    fn unary(&mut self, a: &Image, args: &[f32]) -> Image {
        self.pass(Some(a), None, args, a.linear)
    }
    fn combine(&mut self, a: &Image, b: &Image, op: Composite) -> Image {
        let mut args = vec![
            7.0,
            match op {
                Composite::Over => 0.0,
                Composite::In => 1.0,
                Composite::Out => 2.0,
                Composite::Atop => 3.0,
                Composite::Xor => 4.0,
                Composite::Lighter => 5.0,
                Composite::Arithmetic(_) => 6.0,
            },
        ];
        if let Composite::Arithmetic(k) = op {
            args.extend(k);
        }
        self.pass(Some(a), Some(b), &args, a.linear)
    }
    fn blur(&mut self, src: &Image, sx: f32, sy: f32) -> Image {
        let mut image = src.clone();
        for (sigma, axis, length) in [(sx, [1.0, 0.0], self.size.0), (sy, [0.0, 1.0], self.size.1)]
        {
            if sigma <= 0.0 {
                continue;
            }
            let sigma = sigma.min(self.size.0.max(self.size.1) as f32);
            if sigma < 2.0 {
                let r = (3.0 * sigma).ceil() as i32;
                let weights: Vec<_> = (-r..=r)
                    .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
                    .collect();
                let sum = weights.iter().sum::<f32>();
                let mut args = vec![12.0, axis[0], axis[1], r as f32];
                args.extend(weights.iter().map(|v| v / sum));
                image = self.unary(&image, &args);
            } else {
                let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5)
                    .floor()
                    .max(1.0) as u32;
                let r = d / 2;
                let windows = if d % 2 == 1 {
                    [(r, r); 3]
                } else {
                    [(r, r - 1), (r - 1, r), (r, r)]
                };
                for (left, right) in windows {
                    if (left + right + 1).min(length) <= 64 {
                        image = self
                            .unary(&image, &[16.0, axis[0], axis[1], left as f32, right as f32]);
                        continue;
                    }
                    let mut step = 1;
                    while step < length {
                        image = self.unary(
                            &image,
                            &[13.0, axis[0] * step as f32, axis[1] * step as f32],
                        );
                        step *= 2;
                    }
                    image =
                        self.unary(&image, &[14.0, axis[0], axis[1], left as f32, right as f32]);
                }
            }
        }
        image
    }
    fn morphology(&mut self, src: &Image, rx: usize, ry: usize, dilate: bool) -> Image {
        let mut image = src.clone();
        for (r, axis) in [
            (rx.min(self.size.0 as usize), [1.0, 0.0]),
            (ry.min(self.size.1 as usize), [0.0, 1.0]),
        ] {
            let mut covered = 0;
            while covered < r {
                let step = (2 * covered + 1).min(r - covered);
                image = self.unary(
                    &image,
                    &[
                        15.0,
                        axis[0] * step as f32,
                        axis[1] * step as f32,
                        u8::from(dilate) as f32,
                    ],
                );
                covered += step;
            }
        }
        image
    }
    fn flood(&mut self, c: [f32; 4], linear: bool) -> Image {
        let color = premult_color(c, linear);
        self.pass(
            None,
            None,
            &[4.0, color[0], color[1], color[2], color[3]],
            linear,
        )
    }
    fn space(&mut self, image: Image, linear: bool) -> Image {
        if image.linear == linear {
            return image;
        }
        self.pass(Some(&image), None, &[3.0, u8::from(linear) as f32], linear)
    }
}
fn premult_color([r, g, b, a]: [f32; 4], linear: bool) -> [f32; 4] {
    let channel = |v| {
        if linear {
            super::to_linear(v) * a
        } else {
            v * a
        }
    };
    [channel(r), channel(g), channel(b), a]
}
fn transfer_args(funcs: &[Transfer; 4]) -> Vec<f32> {
    let mut args = vec![9.0, 0.0, 0.0, 0.0, 0.0];
    for (i, f) in funcs.iter().enumerate() {
        args[1 + i] = args.len() as f32;
        match f {
            Transfer::Identity => args.extend([0.0, 0.0]),
            Transfer::Table(t) | Transfer::Discrete(t) => {
                args.extend([
                    if matches!(f, Transfer::Table(_)) {
                        1.0
                    } else {
                        2.0
                    },
                    t.len() as f32,
                ]);
                args.extend(t);
            }
            Transfer::Linear(s, k) => args.extend([3.0, 2.0, *s, *k]),
            Transfer::Gamma(a, e, k) => args.extend([4.0, 3.0, *a, *e, *k]),
        }
    }
    args
}

impl Filter {
    pub(in crate::svg) fn apply_gpu(
        &self,
        source: GpuLayer,
        viewport: Affine,
        ctx: &mut GpuSvg,
    ) -> GpuLayer {
        let device = self.ctm.then(viewport);
        let area = device_area(self.region, device, source.width, source.height);
        let mut output = ctx.layer(source.width, source.height);
        if area.is_empty() {
            return output;
        }
        let mut graph = Graph::new(ctx, area);
        let src = graph.allocate(false);
        let packed_args = [0.0, area.x0 as f32, area.y0 as f32, source.width as f32];
        graph.dispatch(
            None,
            None,
            &src.slot.view,
            Some(&source.buffer),
            &packed_args,
        );
        let [a, b, c, d, ..] = device.0;
        let (sx, sy) = (a.hypot(b), c.hypot(d));
        let mut results = std::collections::HashMap::new();
        let mut last_use = std::collections::HashMap::new();
        for (step, p) in self.primitives.iter().enumerate() {
            let inputs = if let Kind::Merge(inputs) = &p.kind {
                inputs.as_slice()
            } else {
                &p.inputs
            };
            for input in inputs {
                if let Input::Named(name) = input {
                    last_use.insert(name.as_str(), step);
                }
            }
        }
        let mut previous = src.clone();
        let mut alpha = None;
        for (step, p) in self.primitives.iter().enumerate() {
            let mut fetch = |input: &Input, graph: &mut Graph<'_>| {
                let image = match input {
                    Input::Source => src.clone(),
                    Input::SourceAlpha => alpha
                        .get_or_insert_with(|| graph.unary(&src, &[2.0]))
                        .clone(),
                    Input::Previous => previous.clone(),
                    Input::Named(name) => results.get(name.as_str()).unwrap_or(&previous).clone(),
                    Input::Empty => return graph.flood([0.0; 4], p.linear),
                };
                graph.space(image, p.linear)
            };
            let mut result = match &p.kind {
                Kind::Flood(c) => graph.flood(*c, p.linear),
                Kind::Merge(inputs) => {
                    let mut base = graph.flood([0.0; 4], p.linear);
                    for input in inputs {
                        let next = fetch(input, &mut graph);
                        base = graph.combine(&next, &base, Composite::Over);
                    }
                    base
                }
                kind => {
                    let a = fetch(&p.inputs[0], &mut graph);
                    match kind {
                        Kind::Blur(x, y) => graph.blur(&a, x * sx, y * sy),
                        Kind::Offset(x, y) => graph.unary(
                            &a,
                            &[
                                5.0,
                                (x * sx)
                                    .clamp(-(graph.size.0 as f32 + 1.0), graph.size.0 as f32 + 1.0),
                                (y * sy)
                                    .clamp(-(graph.size.1 as f32 + 1.0), graph.size.1 as f32 + 1.0),
                            ],
                        ),
                        Kind::Blend(mode) => {
                            let b = fetch(&p.inputs[1], &mut graph);
                            graph.pass(Some(&a), Some(&b), &[6.0, *mode as u32 as f32], p.linear)
                        }
                        Kind::Composite(op) => {
                            let b = fetch(&p.inputs[1], &mut graph);
                            graph.combine(&a, &b, *op)
                        }
                        Kind::ColorMatrix(m) => {
                            let mut args = vec![8.0];
                            args.extend(m.iter());
                            graph.unary(&a, &args)
                        }
                        Kind::Transfer(funcs) => graph.unary(&a, &transfer_args(funcs)),
                        Kind::Morphology {
                            dilate,
                            radius: (x, y),
                        } => graph.morphology(
                            &a,
                            (x * sx).round() as usize,
                            (y * sy).round() as usize,
                            *dilate,
                        ),
                        Kind::DropShadow {
                            blur: (x, y),
                            offset: (dx, dy),
                            color,
                        } => {
                            let alpha = graph.unary(&a, &[2.0]);
                            let blur = graph.blur(&alpha, x * sx, y * sy);
                            let offset = graph.unary(&blur, &[5.0, dx * sx, dy * sy]);
                            let c = premult_color(*color, p.linear);
                            let shadow = graph.unary(&offset, &[10.0, c[0], c[1], c[2], c[3]]);
                            graph.combine(&a, &shadow, Composite::Over)
                        }
                        Kind::Merge(_) | Kind::Flood(_) => unreachable!(),
                    }
                }
            };
            if let Some(sub) = p.subregion {
                let sub = device_area(sub, device, source.width, source.height);
                result = graph.unary(
                    &result,
                    &[
                        11.0,
                        sub.x0 as f32 - area.x0 as f32,
                        sub.y0 as f32 - area.y0 as f32,
                        sub.x1 as f32 - area.x0 as f32,
                        sub.y1 as f32 - area.y0 as f32,
                    ],
                );
            }
            if let Some(name) = p
                .result
                .as_deref()
                .filter(|name| last_use.get(name).is_some_and(|last| *last > step))
            {
                results.insert(name, result.clone());
            }
            results.retain(|name, _| last_use.get(name).is_some_and(|last| *last > step));
            previous = result;
            if (results.len() as u64 + 2) * u64::from(graph.size.0) * u64::from(graph.size.1)
                > crate::image::PIXELS_MAX
            {
                return source;
            }
        }
        let last = graph.space(previous, false);
        // The export stage writes directly into the next GPU layer in canvas coordinates.
        let unused = texture(&graph.ctx.device, (1, 1));
        let mut args = packed_args;
        args[0] = 1.0;
        graph.dispatch(Some(&last), None, &unused, Some(&output.buffer), &args);
        output.touched = area;
        output
    }
}
