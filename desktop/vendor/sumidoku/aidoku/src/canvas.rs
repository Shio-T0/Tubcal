//! What a source draws on a canvas with.
use serde::Deserialize;

/// A 2D point.
#[derive(Debug, Deserialize)]
pub struct Point {
	pub x: f32,
	pub y: f32,
}

#[derive(Debug, Deserialize)]
pub enum PathOp {
	MoveTo(Point),
	LineTo(Point),
	QuadTo(Point, Point),
	CubicTo(Point, Point, Point),
	Arc(Point, f32, f32, f32),
	Close,
}

/// A 2D path.
#[derive(Debug, Deserialize)]
pub struct Path {
	pub ops: Vec<PathOp>,
}

/// A color with red, green, blue, and alpha components.
#[derive(Debug, Deserialize)]
pub struct Color {
	pub red: f32,
	pub green: f32,
	pub blue: f32,
	pub alpha: f32,
}

/// The endpoint style of a line.
#[derive(Debug, Deserialize)]
pub enum LineCap {
	Round,
	Square,
	Butt,
}

/// The style of connected line joins.
#[derive(Debug, Deserialize)]
pub enum LineJoin {
	Round,
	Bevel,
	Miter,
}

/// The configuration options for drawing strokes.
#[derive(Debug, Deserialize)]
pub struct StrokeStyle {
	pub color: Color,
	pub width: f32,
	pub cap: LineCap,
	pub join: LineJoin,
	pub miter_limit: f32,
	pub dash_array: Vec<f32>,
	pub dash_offset: f32,
}

/// A standard typeface weight.
#[derive(Debug)]
pub enum FontWeight {
	UltraLight = 0,
	Thin = 1,
	Light = 2,
	Regular = 3,
	Medium = 4,
	Semibold = 5,
	Bold = 6,
	Heavy = 7,
	Black = 8,
}

impl From<u8> for FontWeight {
	fn from(value: u8) -> Self {
		match value {
			0 => FontWeight::UltraLight,
			1 => FontWeight::Thin,
			2 => FontWeight::Light,
			3 => FontWeight::Regular,
			4 => FontWeight::Medium,
			5 => FontWeight::Semibold,
			6 => FontWeight::Bold,
			7 => FontWeight::Heavy,
			8 => FontWeight::Black,
			_ => FontWeight::Regular,
		}
	}
}
