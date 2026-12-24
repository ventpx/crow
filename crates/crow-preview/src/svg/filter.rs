//! SVG 滤镜（`<filter>` 元素和 CSS 滤镜函数）的解析与计算。
//!
//! 支持模糊、偏移、填色、合并、混合、合成、颜色矩阵、分量变换、投影、膨胀腐蚀十种原语。只在滤镜
//! 区域内计算，颜色是 0..1 的预乘浮点值，默认在线性 RGB 中计算（`color-interpolation-filters` 的
//! 初始值为 `linearRGB`）。其他滤镜无法绘制时整个滤镜不生效，元素原样绘制并在状态栏提示。

mod device;
mod parsing;
mod primitives;

pub(super) use parsing::*;
pub(super) use primitives::*;

use roxmltree::Node;

use super::render::Area;
use super::syntax::*;
use super::{Parser, fraction};

/// 滤镜的解析结果。
pub(super) enum Parsed {
    /// 解析成功的滤镜。
    Filter(Filter),
    /// 元素不画：滤镜区域按外框计算而元素没有外框，或者滤镜区域为空。
    Hide,
    /// 含有不支持的滤镜效果，整个滤镜不生效；字符串是状态栏提示的内容。
    Unsupported(&'static str),
}

/// 解析后的滤镜：滤镜区域、坐标变换和效果列表。
#[derive(Debug)]
pub(super) struct Filter {
    /// 滤镜区域（x、y、宽、高，元素的用户坐标）。
    region: [f32; 4],
    /// 元素的用户坐标到 SVG 根坐标的变换。
    ctm: Affine,
    /// 滤镜效果（原语），按执行顺序排列。
    primitives: Vec<Primitive>,
}

impl Filter {
    pub(super) fn storage(&self) -> usize {
        let name = |input: &Input| match input {
            Input::Named(s) => s.capacity(),
            _ => 0,
        };
        size_of::<Self>()
            + self.primitives.capacity() * size_of::<Primitive>()
            + self
                .primitives
                .iter()
                .map(|p| {
                    let extra = match &p.kind {
                        Kind::Merge(inputs) => {
                            inputs.capacity() * size_of::<Input>()
                                + inputs.iter().map(name).sum::<usize>()
                        }
                        Kind::ColorMatrix(m) => size_of_val(&**m),
                        Kind::Transfer(t) => {
                            size_of_val(&**t)
                                + t.iter()
                                    .map(|f| match f {
                                        Transfer::Table(v) | Transfer::Discrete(v) => {
                                            v.capacity() * size_of::<f32>()
                                        }
                                        _ => 0,
                                    })
                                    .sum::<usize>()
                        }
                        _ => 0,
                    };
                    p.result.as_ref().map_or(0, String::capacity)
                        + p.inputs.iter().map(name).sum::<usize>()
                        + extra
                })
                .sum::<usize>()
    }
}

/// 一个滤镜效果（原语）及其输入输出设置。
#[derive(Debug)]
struct Primitive {
    kind: Kind,
    /// 两个输入（`in`、`in2`）。
    inputs: [Input; 2],
    /// `result` 属性，供后续原语按名字引用。
    result: Option<String>,
    /// 是否在线性 RGB 中计算。
    linear: bool,
    /// 只在该范围内输出（x、y、宽、高，元素的用户坐标）；`None` 表示整个滤镜区域。
    subregion: Option<[f32; 4]>,
}

#[derive(Debug, Clone, PartialEq)]
enum Input {
    /// `SourceGraphic`：滤镜前的图。
    Source,
    /// `SourceAlpha`：滤镜前的图，只保留透明度。
    SourceAlpha,
    /// `Previous`：上一个原语的结果；第一个原语取源图。
    Previous,
    /// 引用前面某个原语的 `result`。
    Named(String),
    /// BackgroundImage、FillPaint 等未实现的输入：当作全透明。
    Empty,
}

#[derive(Debug)]
enum Kind {
    /// 高斯模糊：x、y 两个方向的标准差（像素）。
    Blur(f32, f32),
    /// 平移量（像素）。
    Offset(f32, f32),
    /// 不预乘的 sRGB 颜色；第 4 项是已乘上 `flood-opacity` 的透明度。
    Flood([f32; 4]),
    /// 合并多个输入，依次按 source-over 叠加。
    Merge(Vec<Input>),
    Blend(Blend),
    Composite(Composite),
    /// 4 × 5 的颜色矩阵，作用在不预乘的颜色上。
    ColorMatrix(Box<[f32; 20]>),
    /// R、G、B、A 四个通道的分量变换。
    Transfer(Box<[Transfer; 4]>),
    DropShadow {
        /// 模糊的标准差（像素）。
        blur: (f32, f32),
        /// 平移量（像素）。
        offset: (f32, f32),
        /// 不预乘的 sRGB 颜色。
        color: [f32; 4],
    },
    Morphology {
        /// 为 `true` 时膨胀（取邻域最大值），否则腐蚀（取最小值）。
        dilate: bool,
        /// 半径（像素），超过图像尺寸时按图像尺寸算。
        radius: (f32, f32),
    },
}

/// 混合模式，由 CSS 的 `mix-blend-mode` 与 `feBlend` 的 `mode` 属性指定。
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(u32)]
pub(super) enum Blend {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
}

/// Porter-Duff 合成算子（`feComposite` 的 `operator` 属性）；`Arithmetic` 带 `k1` 到 `k4` 四个
/// 系数。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Composite {
    /// `over`：上层叠在下层上。
    Over,
    /// `in`：只保留上层与下层重叠的部分。
    In,
    /// `out`：只保留上层不重叠的部分。
    Out,
    /// `atop`：上层叠在下层上，但只保留下层有内容的地方。
    Atop,
    /// `xor`：两层不重叠的部分。
    Xor,
    /// `lighter`：两层相加。
    Lighter,
    Arithmetic([f32; 4]),
}

/// `feFuncR` 等分量变换函数（`feComponentTransfer` 的 `type`）及其参数。
#[derive(Debug, Clone, PartialEq)]
enum Transfer {
    Identity,
    /// 线性插值的查找表；值为 0..1 之间的采样点。
    Table(Vec<f32>),
    /// 阶梯查找表；值为 0..1 之间的采样点。
    Discrete(Vec<f32>),
    /// 线性函数：斜率、截距。
    Linear(f32, f32),
    /// 幂函数：幅度、指数、偏移。
    Gamma(f32, f32, f32),
}

/// 把 sRGB 分量 `c`（0..1）换算为线性 RGB（IEC 61966-2-1 的传递函数）。
fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests;
