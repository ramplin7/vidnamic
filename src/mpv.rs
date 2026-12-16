//! Enlace mínimo a la API C de libmpv (client.h). Solo lo que usamos, sin
//! bindgen, para que compilar sea rápido y no dependa de cabeceras.
#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};

#[repr(C)]
pub struct mpv_handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_client_message {
    pub num_args: c_int,
    pub args: *const *const c_char,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

pub const FORMAT_NONE: c_int = 0;
pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;

pub const EVENT_NONE: c_int = 0;
pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_COMMAND_REPLY: c_int = 5;
pub const EVENT_CLIENT_MESSAGE: c_int = 16;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;

#[repr(C)]
pub struct mpv_render_context {
    _private: [u8; 0],
}

#[repr(C)]
pub struct mpv_render_param {
    pub kind: c_int,
    pub data: *mut c_void,
}

pub const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_SW_SIZE: c_int = 17;
pub const RENDER_PARAM_SW_FORMAT: c_int = 18;
pub const RENDER_PARAM_SW_STRIDE: c_int = 19;
pub const RENDER_PARAM_SW_POINTER: c_int = 20;
pub const RENDER_UPDATE_FRAME: u64 = 1;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;

#[link(name = "mpv")]
extern "C" {
    fn mpv_create() -> *mut mpv_handle;
    fn mpv_initialize(ctx: *mut mpv_handle) -> c_int;
    fn mpv_terminate_destroy(ctx: *mut mpv_handle);
    fn mpv_set_option(ctx: *mut mpv_handle, name: *const c_char, format: c_int, data: *mut c_void) -> c_int;
    fn mpv_set_option_string(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_set_property_string(ctx: *mut mpv_handle, name: *const c_char, data: *const c_char) -> c_int;
    fn mpv_command(ctx: *mut mpv_handle, args: *mut *const c_char) -> c_int;
    fn mpv_command_async(ctx: *mut mpv_handle, reply_userdata: u64, args: *mut *const c_char) -> c_int;
    fn mpv_wait_event(ctx: *mut mpv_handle, timeout: f64) -> *mut mpv_event;
    fn mpv_observe_property(ctx: *mut mpv_handle, reply_userdata: u64, name: *const c_char, format: c_int) -> c_int;
    fn mpv_set_wakeup_callback(ctx: *mut mpv_handle, cb: Option<extern "C" fn(*mut c_void)>, d: *mut c_void);
    fn mpv_error_string(error: c_int) -> *const c_char;
    fn mpv_get_property_string(ctx: *mut mpv_handle, name: *const c_char) -> *mut c_char;
    fn mpv_free(data: *mut c_void);
    pub fn mpv_render_context_create(
        res: *mut *mut mpv_render_context,
        mpv: *mut mpv_handle,
        params: *mut mpv_render_param,
    ) -> c_int;
    pub fn mpv_render_context_render(ctx: *mut mpv_render_context, params: *mut mpv_render_param) -> c_int;
    pub fn mpv_render_context_update(ctx: *mut mpv_render_context) -> u64;
    pub fn mpv_render_context_free(ctx: *mut mpv_render_context);
}

/// Envoltorio fino y seguro sobre un `mpv_handle`.
pub struct Mpv {
    ctx: *mut mpv_handle,
}

pub enum Event {
    Shutdown,
    PropertyString(String, Option<String>),
    PropertyFlag(String, bool),
    /// `None` si la propiedad no está disponible (p. ej. sin vídeo).
    PropertyDouble(String, Option<f64>),
    /// `script-message ...` (lo usan nuestros atajos de teclado y ratón).
    ClientMessage(Vec<String>),
    /// Respuesta a un `command_async_id`.
    CommandReply(u64),
    /// Terminó un salto (o empezó la reproducción) y ya se ve el fotograma.
    PlaybackRestart,
    Other,
}

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

pub fn error_string(code: c_int) -> String {
    unsafe { CStr::from_ptr(mpv_error_string(code)).to_string_lossy().into_owned() }
}

impl Mpv {
    pub fn create() -> Option<Self> {
        let ctx = unsafe { mpv_create() };
        (!ctx.is_null()).then_some(Self { ctx })
    }

    pub fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let (n, v) = (cstr(name), cstr(value));
        match unsafe { mpv_set_option_string(self.ctx, n.as_ptr(), v.as_ptr()) } {
            0.. => Ok(()),
            e => Err(format!("{name}={value}: {}", error_string(e))),
        }
    }

    pub fn set_option_i64(&self, name: &str, mut value: i64) -> Result<(), String> {
        let n = cstr(name);
        let ptr = &mut value as *mut i64 as *mut c_void;
        match unsafe { mpv_set_option(self.ctx, n.as_ptr(), FORMAT_INT64, ptr) } {
            0.. => Ok(()),
            e => Err(format!("{name}: {}", error_string(e))),
        }
    }

    pub fn set_property(&self, name: &str, value: &str) {
        let (n, v) = (cstr(name), cstr(value));
        unsafe { mpv_set_property_string(self.ctx, n.as_ptr(), v.as_ptr()) };
    }

    pub fn get_property(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        let p = unsafe { mpv_get_property_string(self.ctx, n.as_ptr()) };
        if p.is_null() {
            return None;
        }
        let v = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { mpv_free(p as *mut c_void) };
        Some(v)
    }

    pub fn initialize(&self) -> Result<(), String> {
        match unsafe { mpv_initialize(self.ctx) } {
            0.. => Ok(()),
            e => Err(error_string(e)),
        }
    }

    /// Comando síncrono, para órdenes instantáneas (atajos, OSD).
    pub fn command(&self, args: &[&str]) {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        unsafe { mpv_command(self.ctx, ptrs.as_mut_ptr()) };
    }

    /// Comando asíncrono: nunca bloquea el hilo de la UI.
    pub fn command_async(&self, args: &[&str]) {
        self.command_async_id(0, args);
    }

    /// Comando asíncrono cuya respuesta llega como `Event::CommandReply(id)`.
    pub fn command_async_id(&self, id: u64, args: &[&str]) {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        unsafe { mpv_command_async(self.ctx, id, ptrs.as_mut_ptr()) };
    }

    pub fn raw(&self) -> *mut mpv_handle {
        self.ctx
    }

    /// Espera hasta `timeout` segundos a un evento (solo para hilos propios).
    pub fn wait_event_id(&self, timeout: f64) -> c_int {
        unsafe { (*mpv_wait_event(self.ctx, timeout)).event_id }
    }

    pub fn observe(&self, name: &str, format: c_int) {
        let n = cstr(name);
        unsafe { mpv_observe_property(self.ctx, 0, n.as_ptr(), format) };
    }

    /// `cb` se llama desde un hilo de mpv; solo debe despertar al hilo de la UI.
    pub fn set_wakeup_callback(&self, cb: extern "C" fn(*mut c_void), data: *mut c_void) {
        unsafe { mpv_set_wakeup_callback(self.ctx, Some(cb), data) };
    }

    /// Devuelve el siguiente evento pendiente sin esperar.
    pub fn poll_event(&self) -> Option<Event> {
        let ev = unsafe { &*mpv_wait_event(self.ctx, 0.0) };
        match ev.event_id {
            EVENT_NONE => None,
            EVENT_SHUTDOWN => Some(Event::Shutdown),
            EVENT_PROPERTY_CHANGE => {
                let p = unsafe { &*(ev.data as *const mpv_event_property) };
                let name = unsafe { CStr::from_ptr(p.name) }.to_string_lossy().into_owned();
                Some(match p.format {
                    FORMAT_STRING => {
                        let s = unsafe { *(p.data as *const *const c_char) };
                        let v = (!s.is_null())
                            .then(|| unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned());
                        Event::PropertyString(name, v)
                    }
                    FORMAT_FLAG => Event::PropertyFlag(name, unsafe { *(p.data as *const c_int) } != 0),
                    FORMAT_DOUBLE => Event::PropertyDouble(name, Some(unsafe { *(p.data as *const f64) })),
                    FORMAT_NONE => Event::PropertyDouble(name, None),
                    _ => Event::PropertyString(name, None),
                })
            }
            EVENT_COMMAND_REPLY => Some(Event::CommandReply(ev.reply_userdata)),
            EVENT_PLAYBACK_RESTART => Some(Event::PlaybackRestart),
            EVENT_CLIENT_MESSAGE => {
                let m = unsafe { &*(ev.data as *const mpv_event_client_message) };
                let args = (0..m.num_args.max(0) as usize)
                    .map(|i| unsafe { CStr::from_ptr(*m.args.add(i)) }.to_string_lossy().into_owned())
                    .collect();
                Some(Event::ClientMessage(args))
            }
            _ => Some(Event::Other),
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        unsafe { mpv_terminate_destroy(self.ctx) };
    }
}
