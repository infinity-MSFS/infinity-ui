//! Thin WebGL 1 helpers.

use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    HtmlCanvasElement, HtmlImageElement, WebGlBuffer, WebGlFramebuffer, WebGlProgram, WebGlRenderbuffer,
    WebGlRenderingContext as Gl, WebGlShader, WebGlTexture, WebGlUniformLocation,
};

pub fn context(canvas: &HtmlCanvasElement) -> Option<Gl> {
    let options = js_sys::Object::new();
    for (key, value) in [
        ("alpha", true),
        ("antialias", true),
        ("premultipliedAlpha", true),
        ("depth", true),
        ("stencil", false),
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

/// An empty RGBA texture of a size, clamped at the edges.
pub fn rgba(gl: &Gl, w: i32, h: i32, filter: u32) -> Option<WebGlTexture> {
    let t = gl.create_texture()?;
    gl.bind_texture(Gl::TEXTURE_2D, Some(&t));
    gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
        Gl::TEXTURE_2D,
        0,
        Gl::RGBA as i32,
        w,
        h,
        0,
        Gl::RGBA,
        Gl::UNSIGNED_BYTE,
        None,
    )
    .ok()?;
    clamp(gl, filter);
    Some(t)
}

/// Clamp the bound texture at its edges and filter it so.
pub fn clamp(gl: &Gl, filter: u32) {
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, filter as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MAG_FILTER, filter as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_S, Gl::CLAMP_TO_EDGE as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_WRAP_T, Gl::CLAMP_TO_EDGE as i32);
}

/// A texture to draw into, with a stencil buffer if asked for.
pub struct Target {
    pub fb: WebGlFramebuffer,
    pub texture: WebGlTexture,
    pub size: i32,
    _stencil: Option<WebGlRenderbuffer>,
}

impl Target {
    pub fn new(gl: &Gl, size: i32, filter: u32, stencil: bool) -> Option<Self> {
        let texture = rgba(gl, size, size, filter)?;
        let fb = gl.create_framebuffer()?;
        gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&fb));
        gl.framebuffer_texture_2d(Gl::FRAMEBUFFER, Gl::COLOR_ATTACHMENT0, Gl::TEXTURE_2D, Some(&texture), 0);
        let rb = if stencil {
            let rb = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(Gl::RENDERBUFFER, Some(&rb));
            gl.renderbuffer_storage(Gl::RENDERBUFFER, Gl::STENCIL_INDEX8, size, size);
            gl.framebuffer_renderbuffer(Gl::FRAMEBUFFER, Gl::STENCIL_ATTACHMENT, Gl::RENDERBUFFER, Some(&rb));
            gl.bind_renderbuffer(Gl::RENDERBUFFER, None);
            Some(rb)
        } else {
            None
        };
        let complete = gl.check_framebuffer_status(Gl::FRAMEBUFFER) == Gl::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
        complete.then_some(Self {
            fb,
            texture,
            size,
            _stencil: rb,
        })
    }

    /// Draw into it, all of it.
    pub fn bind(&self, gl: &Gl) {
        gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&self.fb));
        gl.viewport(0, 0, self.size, self.size);
    }
}

/// A texture from a loaded image, as it is: no colour conversion and no
/// premultiplying, so heights encoded in colour survive.
pub fn image_texture(gl: &Gl, image: &HtmlImageElement, filter: u32) -> Option<WebGlTexture> {
    let t = gl.create_texture()?;
    gl.bind_texture(Gl::TEXTURE_2D, Some(&t));
    gl.pixel_storei(Gl::UNPACK_COLORSPACE_CONVERSION_WEBGL, Gl::NONE as i32);
    gl.pixel_storei(Gl::UNPACK_PREMULTIPLY_ALPHA_WEBGL, 0);
    gl.pixel_storei(Gl::UNPACK_FLIP_Y_WEBGL, 0);
    gl.tex_image_2d_with_u32_and_u32_and_image(Gl::TEXTURE_2D, 0, Gl::RGBA as i32, Gl::RGBA, Gl::UNSIGNED_BYTE, image)
        .ok()?;
    clamp(gl, filter);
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
