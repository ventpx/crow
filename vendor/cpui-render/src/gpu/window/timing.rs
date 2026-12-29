//! Optional GPU timestamp sampling. A busy readback slot never delays presentation.

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use std::time::Duration;

const QUERY_BYTES: u64 = 3 * wgpu::QUERY_SIZE as u64;
const READBACK_SLOTS: usize = 8;
const PENDING: u8 = 0;
const READY: u8 = 1;
const FAILED: u8 = 2;

pub(super) struct FrameTiming {
    pub size: (u32, u32),
    pub direct: bool,
    pub acquire: Duration,
    pub drawable_wait: Duration,
    pub record: Duration,
    pub encode: Duration,
    pub submit: Duration,
    pub present: Duration,
    pub raster_pixels: u64,
    pub upload_bytes: u64,
}

impl FrameTiming {
    fn log(&self, serial: u64, status: &str, gpu: Option<(f64, f64)>) {
        let us = |duration: Duration| duration.as_secs_f64() * 1_000_000.0;
        let (raster, blit) = gpu.unwrap_or((f64::NAN, f64::NAN));
        let mode = if self.direct { "direct" } else { "staged" };
        eprintln!(
            "CROW gpu_frame={serial} size={}x{} gpu_status={status} gpu_mode={mode} \
             acquire_us={:.3} drawable_wait_us={:.3} record_us={:.3} encode_us={:.3} submit_us={:.3} present_us={:.3} \
             upload_bytes={} raster_pixels={} \
             raster_gpu_us={raster:.3} blit_gpu_us={blit:.3} frame_gpu_us={:.3}",
            self.size.0,
            self.size.1,
            us(self.acquire),
            us(self.drawable_wait),
            us(self.record),
            us(self.encode),
            us(self.submit),
            us(self.present),
            self.upload_bytes,
            self.raster_pixels,
            raster + blit,
        );
    }
}

struct Slot {
    readback: wgpu::Buffer,
    state: Arc<AtomicU8>,
    frame: Option<(u64, FrameTiming)>,
}

struct Queries {
    timestamps: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: [Slot; READBACK_SLOTS],
    ns_per_tick: f64,
}

pub(super) struct Timing {
    serial: u64,
    queries: Option<Queries>,
}

impl Timing {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        std::env::var_os("CROW_GPU_TIMING")?;
        let ns_per_tick = f64::from(queue.get_timestamp_period());
        let queries = (device.features().contains(
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        ) && ns_per_tick.is_finite()
            && ns_per_tick > 0.0)
            .then(|| {
                let timestamps = device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("CPUI frame timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: 3,
                });
                let buffer = |label, usage| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: QUERY_BYTES,
                        usage,
                        mapped_at_creation: false,
                    })
                };
                Queries {
                    timestamps,
                    resolve: buffer(
                        "CPUI resolved timestamps",
                        wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    ),
                    slots: std::array::from_fn(|_| Slot {
                        readback: buffer(
                            "CPUI timestamp readback",
                            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        ),
                        state: Arc::new(AtomicU8::new(PENDING)),
                        frame: None,
                    }),
                    ns_per_tick,
                }
            });
        Some(Self { serial: 0, queries })
    }

    pub fn poll(&mut self, device: &wgpu::Device) {
        let Some(queries) = self.queries.as_mut() else {
            return;
        };
        if !queries.slots.iter().any(|slot| slot.frame.is_some()) {
            return;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        for slot in &mut queries.slots {
            let status = slot.state.load(Ordering::Acquire);
            if status == PENDING {
                continue;
            }
            let Some((serial, frame)) = slot.frame.take() else {
                continue;
            };
            let gpu = if status == READY {
                let data = slot.readback.slice(..).get_mapped_range();
                let ticks = bytemuck::pod_read_unaligned::<[u64; 3]>(&data);
                drop(data);
                slot.readback.unmap();
                gpu_time(ticks, queries.ns_per_tick)
            } else {
                None
            };
            frame.log(serial, if gpu.is_some() { "ok" } else { "invalid" }, gpu);
        }
    }

    pub fn begin(&self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let queries = self.queries.as_ref()?;
        let slot = queries.slots.iter().position(|slot| slot.frame.is_none())?;
        encoder.write_timestamp(&queries.timestamps, 0);
        Some(slot)
    }

    pub fn blit_timestamps(&self) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self
                .queries
                .as_ref()
                .expect("timestamp slot reserved")
                .timestamps,
            beginning_of_pass_write_index: Some(1),
            end_of_pass_write_index: Some(2),
        }
    }

    pub fn copy_timestamp(&self, encoder: &mut wgpu::CommandEncoder, index: u32) {
        encoder.write_timestamp(&self.queries.as_ref().unwrap().timestamps, index);
    }

    pub fn resolve(&self, slot: usize, encoder: &mut wgpu::CommandEncoder) {
        let queries = self.queries.as_ref().expect("timestamp slot reserved");
        encoder.resolve_query_set(&queries.timestamps, 0..3, &queries.resolve, 0);
        encoder.copy_buffer_to_buffer(
            &queries.resolve,
            0,
            &queries.slots[slot].readback,
            0,
            QUERY_BYTES,
        );
    }

    pub fn submitted(&mut self, slot: Option<usize>, frame: FrameTiming) {
        self.serial += 1;
        let (Some(queries), Some(slot)) = (&mut self.queries, slot) else {
            let status = if self.queries.is_some() {
                "busy"
            } else {
                "unsupported"
            };
            frame.log(self.serial, status, None);
            return;
        };
        let slot = &mut queries.slots[slot];
        let state = slot.state.clone();
        state.store(PENDING, Ordering::Release);
        slot.frame = Some((self.serial, frame));
        slot.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let status = if result.is_ok() { READY } else { FAILED };
                state.store(status, Ordering::Release);
            });
    }
}

fn gpu_time([start, blit, end]: [u64; 3], ns_per_tick: f64) -> Option<(f64, f64)> {
    let raster = blit.checked_sub(start)?;
    let blit = end.checked_sub(blit)?;
    // Some drivers use zero or all-ones for failed timestamp samples.
    if start == 0 || end == u64::MAX || start == end {
        return None;
    }
    Some((
        raster as f64 * ns_per_tick / 1000.0,
        blit as f64 * ns_per_tick / 1000.0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_samples_use_the_device_period_and_reject_invalid_counters() {
        assert_eq!(gpu_time([1_000, 1_500, 1_750], 2.0), Some((1.0, 0.5)));
        assert_eq!(gpu_time([1_000, 750, 1_750], 2.0), None);
        assert_eq!(gpu_time([0, 250, 500], 2.0), None);
        assert_eq!(gpu_time([1_000, 1_500, u64::MAX], 2.0), None);
    }
}
