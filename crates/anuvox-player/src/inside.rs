//! mpv as a library inside Anuvox. The desktop window needs this to draw the picture itself.

use crate::transport::{Event, OPTIONS, Transport, event};
use anyhow::{Context, Result, bail};
use libmpv2_sys as sys;
use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_void};

pub struct MpvInside {
    handle: *mut sys::mpv_handle,
    before_close: Option<Box<dyn FnOnce() + Send>>,
}

// SAFETY: libmpv's client functions may be called from any thread.
unsafe impl Send for MpvInside {}

fn check(code: i32, what: &str) -> Result<()> {
    if code >= 0 {
        return Ok(());
    }
    // SAFETY: mpv_error_string always returns a static string.
    let text = unsafe { CStr::from_ptr(sys::mpv_error_string(code)) };
    bail!("mpv: {} ({what})", text.to_string_lossy())
}

/// Copies mpv's value into JSON.
///
/// # Safety
/// `n` must be a valid node as filled in by mpv.
unsafe fn to_json(n: &sys::mpv_node) -> Value {
    // SAFETY: mpv sets the union field that belongs to `format`, and lists hold `num` entries.
    unsafe {
        match n.format {
            sys::mpv_format_MPV_FORMAT_STRING => json!(CStr::from_ptr(n.u.string).to_string_lossy()),
            sys::mpv_format_MPV_FORMAT_FLAG => json!(n.u.flag != 0),
            sys::mpv_format_MPV_FORMAT_INT64 => json!(n.u.int64),
            sys::mpv_format_MPV_FORMAT_DOUBLE => json!(n.u.double_),
            sys::mpv_format_MPV_FORMAT_NODE_ARRAY => {
                let list = &*n.u.list;
                (0..list.num as usize).map(|i| to_json(&*list.values.add(i))).collect()
            }
            sys::mpv_format_MPV_FORMAT_NODE_MAP => {
                let list = &*n.u.list;
                let entry = |i: usize| (CStr::from_ptr(*list.keys.add(i)).to_string_lossy().into_owned(), to_json(&*list.values.add(i)));
                Value::Object((0..list.num as usize).map(entry).collect::<Map<_, _>>())
            }
            _ => Value::Null,
        }
    }
}

impl MpvInside {
    /// `options` are added after Anuvox's own and so can change them.
    pub fn start(options: &[(&str, &str)]) -> Result<MpvInside> {
        Ok(Self::start_with(options, &[])?.0)
    }

    fn option(&self, name: &str, value: &str) -> Result<()> {
        let (key, text) = (CString::new(name)?, CString::new(value)?);
        // SAFETY: both strings live until the call returns.
        check(unsafe { sys::mpv_set_option_string(self.handle, key.as_ptr(), text.as_ptr()) }, name)
    }

    /// As [`Self::start`], with the user's own options. Says which of those mpv refused.
    pub fn start_with(options: &[(&str, &str)], own: &[(String, String)]) -> Result<(MpvInside, Vec<String>)> {
        // mpv refuses to start when numbers are written the local way, with a comma.
        // SAFETY: called before mpv or any thread of it exists.
        unsafe { libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr()) };
        // SAFETY: no arguments; the result is checked.
        let handle = unsafe { sys::mpv_create() };
        if handle.is_null() {
            bail!("mpv could not be created");
        }
        let mpv = MpvInside { handle, before_close: None };
        for (k, v) in OPTIONS.iter().chain(options) {
            mpv.option(k, v)?;
        }
        // The user's own come last and may fail: a typing mistake must not cost the player.
        let refused = own.iter().filter_map(|(k, v)| mpv.option(k, v).err()).map(|e| format!("{e:#}")).collect();
        // SAFETY: a fresh, not yet initialized handle.
        check(unsafe { sys::mpv_initialize(mpv.handle) }, "start")?;
        Ok((mpv, refused))
    }

    /// Runs once before mpv ends, however that comes about. Whoever draws mpv's picture must
    /// free the render context here: mpv must not end before it.
    pub fn before_close(&mut self, f: impl FnOnce() + Send + 'static) {
        self.before_close = Some(Box::new(f));
    }

    /// For creating the render context. Valid as long as `self`.
    pub fn handle(&self) -> *mut sys::mpv_handle {
        self.handle
    }
}

impl Transport for MpvInside {
    fn command(&mut self, args: &[&str]) -> Result<()> {
        let owned = args.iter().map(|a| CString::new(*a)).collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<_> = owned.iter().map(|a| a.as_ptr()).chain([std::ptr::null()]).collect();
        // SAFETY: a null-terminated list of strings that live until the call returns.
        check(unsafe { sys::mpv_command(self.handle, pointers.as_mut_ptr()) }, args.first().unwrap_or(&""))
    }

    fn set(&mut self, property: &str, value: Value) -> Result<()> {
        let text = match &value {
            Value::String(s) => s.clone(),
            Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
            Value::Number(n) => n.to_string(),
            _ => bail!("cannot set {property} to {value}"),
        };
        let (name, text) = (CString::new(property)?, CString::new(text)?);
        // SAFETY: both strings live until the call returns.
        check(unsafe { sys::mpv_set_property_string(self.handle, name.as_ptr(), text.as_ptr()) }, property)
    }

    fn get(&mut self, property: &str) -> Result<Value> {
        let name = CString::new(property)?;
        // SAFETY: a zeroed node is the empty value; mpv fills it in, and it is freed after copying.
        unsafe {
            let mut node: sys::mpv_node = std::mem::zeroed();
            let code = sys::mpv_get_property(self.handle, name.as_ptr(), sys::mpv_format_MPV_FORMAT_NODE, (&raw mut node).cast::<c_void>());
            check(code, property)?;
            let value = to_json(&node);
            sys::mpv_free_node_contents(&mut node);
            Ok(value)
        }
    }

    fn observe(&mut self, property: &str) -> Result<()> {
        let name = CString::new(property)?;
        // SAFETY: the name is copied by mpv.
        check(unsafe { sys::mpv_observe_property(self.handle, 1, name.as_ptr(), sys::mpv_format_MPV_FORMAT_NODE) }, property)
    }

    fn listen(&mut self, level: &str) -> Result<()> {
        let level = CString::new(level)?;
        // SAFETY: the level is copied by mpv.
        check(unsafe { sys::mpv_request_log_messages(self.handle, level.as_ptr()) }, "log messages")
    }

    fn next_event(&mut self) -> Option<Event> {
        loop {
            // SAFETY: the event stays valid until the next call; it is copied before that.
            // mpv_event_to_node gives the same form as the JSON IPC, so both are read alike.
            let parsed = unsafe {
                let e = sys::mpv_wait_event(self.handle, 0.0);
                if (*e).event_id == sys::mpv_event_id_MPV_EVENT_NONE {
                    return None;
                }
                let mut node: sys::mpv_node = std::mem::zeroed();
                let parsed = if sys::mpv_event_to_node(&mut node, e) >= 0 { event(&to_json(&node)) } else { None };
                sys::mpv_free_node_contents(&mut node);
                parsed
            };
            if parsed.is_some() {
                return parsed;
            }
        }
    }

    fn close(&mut self) {
        if !self.handle.is_null() {
            if let Some(f) = self.before_close.take() {
                f();
            }
            // SAFETY: called once; the handle is not used afterwards.
            unsafe { sys::mpv_terminate_destroy(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

impl Drop for MpvInside {
    fn drop(&mut self) {
        self.close();
    }
}

/// Starts mpv without picture and sound, to check that the library works.
pub fn check_installed() -> Result<String> {
    let mut mpv = MpvInside::start(&[("vo", "null"), ("ao", "null")]).context("the mpv library does not work")?;
    Ok(mpv.get("mpv-version")?.as_str().unwrap_or_default().into())
}
