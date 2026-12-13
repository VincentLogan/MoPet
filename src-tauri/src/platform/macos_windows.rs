// CoreGraphics window enumeration is read-only. Window titles can be absent
// when the system has not granted screen capture access.
use std::{
    ffi::{c_char, c_void, CStr},
    ptr,
};

use super::matching::Window;

type Cf = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    origin: Point,
    size: Size,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreate(source: Cf) -> Cf;
    fn CGEventGetLocation(event: Cf) -> Point;
    fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> Cf;
    fn CGRectMakeWithDictionaryRepresentation(dictionary: Cf, rect: *mut Rect) -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(id: u32) -> Rect;
    static kCGWindowOwnerPID: Cf;
    static kCGWindowOwnerName: Cf;
    static kCGWindowName: Cf;
    static kCGWindowLayer: Cf;
    static kCGWindowBounds: Cf;
    static kCGWindowNumber: Cf;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: Cf) -> isize;
    fn CFArrayGetValueAtIndex(array: Cf, index: isize) -> Cf;
    fn CFDictionaryGetValue(dictionary: Cf, key: Cf) -> Cf;
    fn CFNumberGetValue(number: Cf, number_type: isize, value: *mut c_void) -> bool;
    fn CFStringGetCString(string: Cf, buffer: *mut c_char, capacity: isize, encoding: u32) -> bool;
    fn CFRelease(value: Cf);
}

const ON_SCREEN_ONLY: u32 = 1;
const EXCLUDE_DESKTOP: u32 = 16;
const SINT64: isize = 4;
const UTF8: u32 = 0x0800_0100;

struct OwnedArray(Cf);
impl Drop for OwnedArray {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn number(row: Cf, key: Cf) -> Option<i64> {
    let value = unsafe { CFDictionaryGetValue(row, key) };
    let mut number = 0i64;
    (!value.is_null()
        && unsafe { CFNumberGetValue(value, SINT64, ptr::from_mut(&mut number).cast()) })
    .then_some(number)
}

fn string(row: Cf, key: Cf) -> String {
    let value = unsafe { CFDictionaryGetValue(row, key) };
    let mut buffer = [0 as c_char; 2048];
    if value.is_null()
        || !unsafe { CFStringGetCString(value, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) }
    {
        return String::new();
    }
    unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

pub struct MacWindow {
    pub window: Window,
    bounds: Rect,
}

pub fn cursor_position() -> Option<(f64, f64)> {
    // CoreGraphics uses global points with the primary display's top-left as origin.
    let event = unsafe { CGEventCreate(ptr::null()) };
    if event.is_null() {
        return None;
    }
    let point = unsafe { CGEventGetLocation(event) };
    unsafe { CFRelease(event) };
    Some((point.x, point.y))
}

pub fn windows(on_screen: bool) -> Vec<MacWindow> {
    let flags = EXCLUDE_DESKTOP | if on_screen { ON_SCREEN_ONLY } else { 0 };
    let rows = unsafe { CGWindowListCopyWindowInfo(flags, 0) };
    if rows.is_null() {
        return Vec::new();
    }
    let rows = OwnedArray(rows);
    (0..unsafe { CFArrayGetCount(rows.0) })
        .filter_map(|index| unsafe {
            let row = CFArrayGetValueAtIndex(rows.0, index);
            if number(row, kCGWindowLayer)? != 0 {
                return None;
            }
            let mut bounds = Rect::default();
            let value = CFDictionaryGetValue(row, kCGWindowBounds);
            if value.is_null()
                || !CGRectMakeWithDictionaryRepresentation(value, &mut bounds)
                || bounds.size.width <= 0.0
                || bounds.size.height <= 0.0
            {
                return None;
            }
            Some(MacWindow {
                window: Window {
                    id: format!("0x{:x}", number(row, kCGWindowNumber)?),
                    pid: number(row, kCGWindowOwnerPID)?.try_into().ok()?,
                    title: string(row, kCGWindowName),
                    class: string(row, kCGWindowOwnerName),
                },
                bounds,
            })
        })
        .collect()
}

pub fn fullscreen_active() -> bool {
    let display = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    // The first ordinary window intersecting the primary display is in front.
    windows(true)
        .into_iter()
        .find(|item| {
            let rect = item.bounds;
            item.window.pid != std::process::id()
                && rect.origin.x < display.origin.x + display.size.width
                && rect.origin.x + rect.size.width > display.origin.x
                && rect.origin.y < display.origin.y + display.size.height
                && rect.origin.y + rect.size.height > display.origin.y
        })
        .is_some_and(|item| {
            let rect = item.bounds;
            (rect.origin.x - display.origin.x).abs() <= 1.0
                && (rect.origin.y - display.origin.y).abs() <= 1.0
                && (rect.size.width - display.size.width).abs() <= 1.0
                && (rect.size.height - display.size.height).abs() <= 1.0
        })
}
