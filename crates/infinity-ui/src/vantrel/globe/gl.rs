//! Thin WebGL 1 helpers.

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    HtmlCanvasElement, WebGlBuffer, WebGlProgram, WebGlRenderingContext as Gl, WebGlShader,
    WebGlTexture, WebGlUniformLocation,
};

pub fn context(canvas: &HtmlCanvasElement) -> Option<Gl> {
    let options = js_sys::Object::new();
    for (key, value) in [
        ("alpha", true),
        ("antialias", true),
        ("premultipliedAlpha", true),
        ("depth", true),
    ] {
        let _ = js_sys::Reflect::set(&options, &key.into(), &JsValue::from_bool(value));
    }
    canvas
        .get_context_with_context_options("webgl", &options)
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<Gl>().ok())
}

fn shader(gl: &Gl, kind: u32, src: &str) -> Result<WebGlShader, String> {
    let s = gl.create_shader(kind).ok_or("no shader")?;
    gl.shader_source(&s, src);
    gl.compile_shader(&s);
    if gl
        .get_shader_parameter(&s, Gl::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(s)
    } else {
        Err(gl.get_shader_info_log(&s).unwrap_or_default())
    }
}

/// A linked program and its uniform locations, looked up by name.
pub struct Program {
    pub program: WebGlProgram,
}

impl Program {
    pub fn new(gl: &Gl, vs: &str, fs: &str) -> Result<Self, String> {
        let p = gl.create_program().ok_or("no program")?;
        gl.attach_shader(&p, &shader(gl, Gl::VERTEX_SHADER, vs)?);
        gl.attach_shader(&p, &shader(gl, Gl::FRAGMENT_SHADER, fs)?);
        gl.link_program(&p);
        if gl
            .get_program_parameter(&p, Gl::LINK_STATUS)
            .as_bool()
            .unwrap_or(false)
        {
            Ok(Self { program: p })
        } else {
            Err(gl.get_program_info_log(&p).unwrap_or_default())
        }
    }

    pub fn uniform(&self, gl: &Gl, name: &str) -> Option<WebGlUniformLocation> {
        gl.get_uniform_location(&self.program, name)
    }

    pub fn attrib(&self, gl: &Gl, name: &str) -> u32 {
        u32::try_from(gl.get_attrib_location(&self.program, name)).unwrap_or(0)
    }
}

pub fn buffer(gl: &Gl, data: &[f32], usage: u32) -> Option<WebGlBuffer> {
    let b = gl.create_buffer()?;
    gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&b));
    let array = js_sys::Float32Array::from(data);
    gl.buffer_data_with_array_buffer_view(Gl::ARRAY_BUFFER, &array, usage);
    Some(b)
}

pub fn update(gl: &Gl, b: &WebGlBuffer, data: &[f32]) {
    gl.bind_buffer(Gl::ARRAY_BUFFER, Some(b));
    let array = js_sys::Float32Array::from(data);
    gl.buffer_data_with_array_buffer_view(Gl::ARRAY_BUFFER, &array, Gl::DYNAMIC_DRAW);
}

/// A single-channel texture, linearly filtered, wrapping in x.
pub fn luminance(gl: &Gl, w: u32, h: u32, data: &[u8]) -> Option<WebGlTexture> {
    let t = gl.create_texture()?;
    gl.bind_texture(Gl::TEXTURE_2D, Some(&t));
    gl.pixel_storei(Gl::UNPACK_ALIGNMENT, 1);
    gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
        Gl::TEXTURE_2D,
        0,
        Gl::LUMINANCE as i32,
        w as i32,
        h as i32,
        0,
        Gl::LUMINANCE,
        Gl::UNSIGNED_BYTE,
        Some(data),
    )
    .ok()?;
    // No mipmaps: longitude wraps in the shader, and the jump at the
    // antimeridian would pick the smallest level along a seam.
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, Gl::LINEAR as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MAG_FILTER, Gl::LINEAR as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_S, Gl::REPEAT as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_T, Gl::CLAMP_TO_EDGE as i32);
    Some(t)
}

/// Split an f64 into two f32 whose sum is it to about a millimetre at
/// Earth scale, for subtracting the eye on the GPU.
pub fn split(v: [f64; 3]) -> ([f32; 3], [f32; 3]) {
    let hi = v.map(|c| c as f32);
    let lo = [
        (v[0] - f64::from(hi[0])) as f32,
        (v[1] - f64::from(hi[1])) as f32,
        (v[2] - f64::from(hi[2])) as f32,
    ];
    (hi, lo)
}
