#[deny(clippy::float_arithmetic)]
pub mod audit;
#[deny(clippy::float_arithmetic)]
pub mod diff;
#[deny(clippy::float_arithmetic)]
mod header_claims;
#[deny(clippy::float_arithmetic)]
pub mod identify;
#[deny(clippy::float_arithmetic)]
pub mod ingest;
#[deny(clippy::float_arithmetic)]
pub mod inspect;
#[deny(clippy::float_arithmetic)]
pub mod load;
#[deny(clippy::float_arithmetic)]
pub mod measure;
#[deny(clippy::float_arithmetic)]
pub mod outline_infer;
#[deny(clippy::float_arithmetic)]
pub mod query;
#[deny(clippy::float_arithmetic)]
pub mod x2;
// render 的栅格化与 PDF 使用浮点（ARCH-007 例外），其余模块禁止浮点运算
#[deny(clippy::float_arithmetic)]
pub mod annotate;
pub mod render;
