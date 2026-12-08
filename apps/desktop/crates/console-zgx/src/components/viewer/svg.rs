//! SVG rasterization using resvg and usvg.
//!
//! Not ported: the zgx crate has no usvg/resvg/tiny-skia dependencies, and it
//! does not need them — `svg()` renders `SvgData` natively, so `ImagePreview`
//! hands SVG bytes straight to it. The GPUI `rasterize_svg` helper has no
//! compose counterpart.
