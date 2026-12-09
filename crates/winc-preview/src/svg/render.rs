//! Records parsed SVG geometry into GPU scene passes.

use zeno::Command;

use super::gpu::GpuLayer;
use super::syntax::Affine;
use super::*;

mod gpu_scene;

/// 画布上的一块矩形区域（像素，右边界和下边界不含）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Area {
    /// 左边界（像素列号，含）。
    pub x0: usize,
    /// 上边界（像素行号，含）。
    pub y0: usize,
    /// 右边界（像素列号，不含）。
    pub x1: usize,
    /// 下边界（像素行号，不含）。
    pub y1: usize,
}

impl Area {
    /// 空区域，`x0`、`y0` 取最大值，`x1`、`y1` 为 0；与任何区域求并集时结果等于对方。
    pub(super) const EMPTY: Area = Area {
        x0: usize::MAX,
        y0: usize::MAX,
        x1: 0,
        y1: 0,
    };

    /// 是否为空区域（宽或高为 0）。
    pub(super) fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// 返回同时包含 `self` 和 `o` 的最小矩形；`o` 为空时返回 `self`。
    fn union(self, o: Area) -> Area {
        if o.is_empty() {
            return self;
        }
        Area {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    /// 返回 `self` 与 `o` 的交集；二者不相交时返回空区域。
    pub(super) fn intersect(self, o: Area) -> Area {
        Area {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }
}

/// 画布坐标的范围上限（像素），`device_path` 把路径坐标限制在 `-LIMIT` 到 `LIMIT` 之间。
///
/// zeno 的光栅化使用 24.8 定点数（8 位小数），`dx * fy1` 这类 `i32` 乘积在坐标达到
/// 2^15 = 32768 像素时会溢出（release 回绕，debug 构建 panic），描边还会向外扩出线宽。
/// 8192 像素为溢出界限的四分之一：预览按编辑区的物理像素尺寸渲染，一般小于该值，被限制掉的
/// 部分在画布之外。
const LIMIT: f32 = 8192.0;

/// 光栅化时整张图长边的上限（像素），等于画布坐标的范围上限。
///
/// 不超过时，图内的坐标都在范围之内，按原样绘制；超过时，坐标超出范围的形状被限制到范围的
/// 边缘而变形。按显示大小光栅化的调用方据此限制大小，更大的显示大小改为缩放位图。
pub const MAX_EDGE: u32 = LIMIT as u32;

/// 一条描边最多绘制的虚线段数（段），超过时按实线描边。
///
/// 依据 Skia 的 `kMaxDashCount`。zeno 把短于 1 像素的虚线画成实线，但更长的虚线在由大量
/// 线段组成的路径上仍可以产生数百万段，每段单独生成轮廓：120 万段实测约 30 秒（release
/// 构建）。
const MAX_DASHES: f32 = 1_000_000.0;

/// 路径长度的上限估计（与坐标同单位），取各段起点、控制点、终点依次相连的折线长度，
/// 不小于曲线的实际长度。
/// 不小于曲线的实际长度。
fn path_length(path: &[Command]) -> f32 {
    let (mut length, mut at, mut start) = (0.0, zeno::Point::ZERO, zeno::Point::ZERO);
    let mut go = |to: zeno::Point, at: &mut zeno::Point| {
        length += (to - *at).length();
        *at = to;
    };
    for c in path {
        match *c {
            Command::MoveTo(p) => (at, start) = (p, p),
            Command::LineTo(p) => go(p, &mut at),
            Command::QuadTo(a, p) => [a, p].into_iter().for_each(|q| go(q, &mut at)),
            Command::CurveTo(a, b, p) => [a, b, p].into_iter().for_each(|q| go(q, &mut at)),
            Command::Close => go(start, &mut at),
        }
    }
    length
}

/// 返回变换到画布坐标后的路径，每个坐标限制在 `-LIMIT` 到 `LIMIT` 之间。
fn device_path(path: &[Command], t: Affine) -> Vec<Command> {
    map_points(path, |p| {
        let (x, y) = t.apply(p.x, p.y);
        zeno::Point::new(x.clamp(-LIMIT, LIMIT), y.clamp(-LIMIT, LIMIT))
    })
}

impl Drawing {
    /// 把图形绘制为 `width` × `height` 像素的位图（非预乘的 RGBA）。
    ///
    /// `width` 或 `height` 为 0 时按 1 处理。
    ///
    /// # Panics
    ///
    /// 硬件 GPU 不可用或滤镜图层超出设备限制时会终止本次绘制；需要接收错误时使用 [`Self::try_render`]。
    pub fn render(&self, width: u32, height: u32) -> Pixels {
        self.try_render(width, height).expect("render SVG on GPU")
    }

    /// 在 GPU 上绘制与 [`Self::render`] 相同的位图。
    ///
    /// # Errors
    ///
    /// 无法取得硬件 GPU、滤镜图层超出设备限制或无法分配输出时返回原因。
    pub fn try_render(&self, width: u32, height: u32) -> Result<Pixels, String> {
        self.try_render_region((width, height), [0, 0, width, height])
    }

    /// 绘制整张图为 `size`（宽、高，像素）时其中 `region` 部分的位图（非预乘的 RGBA）。
    ///
    /// `region` 依次为该部分左上角的横、纵坐标和宽、高（像素），结果的大小为其宽、高；`size` 与
    /// `region` 的宽、高为 0 时按 1 处理。`size` 的长边不应超过 [`MAX_EDGE`]。内存取决于
    /// `region` 的大小，与 `size` 无关。
    ///
    /// 滤镜只处理 `region` 内的像素：边缘处的模糊等滤镜结果与绘制整张图后裁剪略有差别。
    ///
    /// # Panics
    ///
    /// 硬件 GPU 不可用或滤镜图层超出设备限制时会终止本次绘制；需要接收错误时使用 [`Self::try_render_region`]。
    pub fn render_region(&self, size: (u32, u32), [x, y, width, height]: [u32; 4]) -> Pixels {
        self.try_render_region(size, [x, y, width, height])
            .expect("render SVG region on GPU")
    }

    /// 在 GPU 上绘制与 [`Self::render_region`] 相同的区域。
    ///
    /// # Errors
    ///
    /// 无法取得硬件 GPU、滤镜图层超出设备限制或无法分配输出时返回原因。
    pub fn try_render_region(
        &self,
        size: (u32, u32),
        [x, y, width, height]: [u32; 4],
    ) -> Result<Pixels, String> {
        let whole = (size.0.max(1) as f32, size.1.max(1) as f32);
        gpu_scene::render(self, whole, [x, y, width.max(1), height.max(1)])
    }
}

/// 外框 `rect` 经 `to_pixels` 变换、再向外扩 `grow` 像素后，是否与画布有交集。
///
/// 坐标不是有限数时按有交集处理。
fn on_canvas(rect: [f32; 4], to_pixels: Affine, grow: f32, layer: &GpuLayer) -> bool {
    let [x, y, w, h] = rect;
    let corners =
        [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(x, y)| to_pixels.apply(x, y));
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in corners {
        if !x.is_finite() || !y.is_finite() {
            return true;
        }
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    x1 + grow >= 0.0
        && y1 + grow >= 0.0
        && x0 - grow <= layer.width as f32
        && y0 - grow <= layer.height as f32
}

/// 形状的描边超出路径外框的最大距离（画布像素），含 1 像素的抗锯齿边缘；没有描边时为 1。
fn outset(shape: &Shape, to_pixels: Affine) -> f32 {
    let Some((_, style)) = &shape.stroke else {
        return 1.0;
    };
    let [a, b, c, d, ..] = to_pixels.0;
    let scale = (a * a + b * b).sqrt().max((c * c + d * d).sqrt());
    let factor = if style.non_scaling { 1.0 } else { scale };
    // 尖角最远伸出半个线宽的 `miter` 倍，方形线帽伸出半个线宽的 √2 倍。
    style.width * factor * 0.5 * style.miter.max(1.5) + 1.0
}

/// `items` 中是否有图元落在画布内；带滤镜的组按落在画布内处理。
fn any_on_canvas(items: &[Item], layer: &GpuLayer, viewport: Affine) -> bool {
    items.iter().any(|item| match item {
        Item::Shape(shape) => {
            let to_pixels = shape.transform.then(viewport);
            on_canvas(shape.bounds, to_pixels, outset(shape, to_pixels), layer)
        }
        Item::Image(image) => on_canvas(
            image_rect(image),
            image.transform.then(viewport),
            1.0,
            layer,
        ),
        Item::Group(group) => {
            group.filter.is_some() || any_on_canvas(&group.items, layer, viewport)
        }
    })
}

/// 图片在自己坐标里的外框 `[x, y, w, h]`。
fn image_rect(image: &ImageItem) -> [f32; 4] {
    [
        0.0,
        0.0,
        image.pixels.width as f32,
        image.pixels.height as f32,
    ]
}
