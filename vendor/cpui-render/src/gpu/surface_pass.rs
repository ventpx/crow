//! Fullscreen tile composition into the native attachment without a resident pixel copy.

pub(super) fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("CPUI direct surface composition"),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("direct_vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("direct_fragment"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[("STAGED", 0.0)],
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview: None,
        cache: None,
    })
}

pub(super) struct SurfacePass<'a> {
    pub pipeline: &'a wgpu::RenderPipeline,
    pub view: &'a wgpu::TextureView,
    pub timestamps: Option<wgpu::RenderPassTimestampWrites<'a>>,
}

impl SurfacePass<'_> {
    pub fn encode(
        self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        entries: &[wgpu::BindGroupEntry<'_>],
    ) {
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CPUI surface composition resources"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("CPUI direct surface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: self.timestamps,
            occlusion_query_set: None,
        });
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}
