//! Macroquad image/scene rendering. Aspect-preserving cover composition is
//! computed only when the viewport changes; the frame path is allocation free.

use macroquad::material::{
    Material, MaterialParams, gl_use_default_material, gl_use_material, load_material,
};
use macroquad::prelude::{
    DrawTextureParams, Rect, ShaderSource, UniformDesc, UniformType, Vec2, WHITE,
};
use macroquad::texture::{Texture2D, draw_texture_ex};
use macroquad::window::{clear_background, screen_height, screen_width};

use crate::animation::{SceneState, Vec2 as MathVec2};
use crate::config::Config;

const VERTEX_SHADER: &str = r#"#version 100
precision mediump float;

attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;

uniform mat4 Model;
uniform mat4 Projection;
uniform vec2 Tilt;
uniform vec2 Pivot;

varying lowp vec2 uv;
varying lowp vec4 color;

void main() {
    uv = texcoord;
    color = color0 / 255.0;

    // Small-angle X/Y tilt of the foreground quad around the viewport center,
    // with a cheap perspective divide. UVs are untouched, so cover cropping
    // remains correct.
    vec2 p = position.xy - Pivot;
    float sx = sin(Tilt.x);
    float cx = cos(Tilt.x);
    float sy = sin(Tilt.y);
    float cy = cos(Tilt.y);

    float y1 = p.y * cx;
    float z1 = p.y * sx;
    float x2 = p.x * cy - z1 * sy;
    float z2 = p.x * sy + z1 * cy;

    float w = clamp(1.0 + z2 / 1400.0, 0.55, 1.8);
    vec2 tilted = vec2(x2, y1) / w + Pivot;
    gl_Position = Projection * Model * vec4(tilted, position.z, 1.0);
}"#;

const FRAGMENT_SHADER: &str = r#"#version 100
precision mediump float;

varying lowp vec4 color;
varying lowp vec2 uv;

uniform sampler2D Texture;

void main() {
    gl_FragColor = color * texture2D(Texture, uv);
}"#;

struct Layer {
    texture: Texture2D,
    dest_size: Vec2,
    origin: Vec2,
    source: Rect,
}

impl Layer {
    fn new(texture: Texture2D, viewport: Vec2, overscan: f32) -> Self {
        let size = texture.size();
        let scale = (viewport.x * overscan / size.x).max(viewport.y * overscan / size.y);
        let dest_size = Vec2::new(size.x * scale, size.y * scale);
        let origin = Vec2::new(
            (viewport.x - dest_size.x) * 0.5,
            (viewport.y - dest_size.y) * 0.5,
        );
        let source = Rect {
            x: 0.0,
            y: 0.0,
            w: size.x,
            h: size.y,
        };
        Self {
            texture,
            dest_size,
            origin,
            source,
        }
    }

    fn draw(&self, offset: MathVec2) {
        let position = Vec2::new(self.origin.x + offset.x, self.origin.y + offset.y);
        draw_texture_ex(
            &self.texture,
            position.x,
            position.y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(self.dest_size),
                source: Some(self.source),
                ..Default::default()
            },
        );
    }
}

fn load_texture_file(path: &std::path::Path) -> Option<Texture2D> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("cannot read image '{}': {error}", path.display());
            return None;
        }
    };
    let decoded = match image::load_from_memory(&bytes) {
        Ok(image) => image.to_rgba8(),
        Err(error) => {
            eprintln!("cannot decode image '{}': {error}", path.display());
            return None;
        }
    };
    Some(Texture2D::from_rgba8(
        decoded.width() as u16,
        decoded.height() as u16,
        decoded.as_raw(),
    ))
}

pub struct SceneRenderer {
    background: Option<Texture2D>,
    foreground: Option<Texture2D>,
    material: Option<Material>,
    background_layer: Option<Layer>,
    foreground_layer: Option<Layer>,
    viewport: Vec2,
    overscan: f32,
}

impl SceneRenderer {
    pub fn load(config: &Config) -> Self {
        // Decode synchronously: macroquad's async `load_texture` needs extra
        // event-loop turns, which a blocking event loop does not provide until
        // we explicitly schedule them.
        let background = load_texture_file(&config.background);
        let foreground = load_texture_file(&config.foreground);

        let material = match load_material(
            ShaderSource::Glsl {
                vertex: VERTEX_SHADER,
                fragment: FRAGMENT_SHADER,
            },
            MaterialParams {
                uniforms: vec![
                    UniformDesc::new("Tilt", UniformType::Float2),
                    UniformDesc::new("Pivot", UniformType::Float2),
                ],
                ..Default::default()
            },
        ) {
            Ok(material) => Some(material),
            Err(error) => {
                eprintln!("foreground tilt shader unavailable ({error}); drawing without tilt");
                None
            }
        };

        Self {
            background,
            foreground,
            material,
            background_layer: None,
            foreground_layer: None,
            viewport: Vec2::new(0.0, 0.0),
            overscan: config.motion.overscan,
        }
    }

    pub fn draw(&mut self, state: SceneState) {
        let viewport = Vec2::new(screen_width(), screen_height());
        if viewport != self.viewport {
            self.viewport = viewport;
            self.background_layer = self
                .background
                .as_ref()
                .map(|texture| Layer::new(texture.clone(), viewport, self.overscan));
            self.foreground_layer = self
                .foreground
                .as_ref()
                .map(|texture| Layer::new(texture.clone(), viewport, self.overscan));
        }

        clear_background(macroquad::prelude::BLACK);

        if let Some(layer) = &self.background_layer {
            layer.draw(state.background_offset);
        } else {
            clear_background(macroquad::prelude::DARKGRAY);
        }

        let Some(layer) = &self.foreground_layer else {
            return;
        };

        if let Some(material) = &self.material {
            material.set_uniform("Tilt", [state.tilt.x, state.tilt.y]);
            material.set_uniform("Pivot", [viewport.x * 0.5, viewport.y * 0.5]);
            gl_use_material(material);
            layer.draw(state.foreground_offset);
            gl_use_default_material();
        } else {
            layer.draw(state.foreground_offset);
        }
    }
}
