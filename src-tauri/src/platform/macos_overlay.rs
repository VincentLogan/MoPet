use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use tauri::{WebviewWindow, WindowEvent};

use super::{
    geometry::{drag_captures_cursor, hit_test, pointer_pixels},
    macos_windows,
};
use crate::InputRect;

#[derive(Default)]
struct Regions {
    rects: Vec<InputRect>,
    viewport: (u32, u32),
    origin: (i32, i32),
    size: (i32, i32),
    scale: f64,
}

#[derive(Default)]
pub struct OverlayInput {
    regions: Mutex<Regions>,
    suppressed: AtomicBool,
    destroyed: AtomicBool,
}

impl OverlayInput {
    pub fn set_regions(&self, rects: Vec<InputRect>, width: u32, height: u32) {
        let mut regions = self.regions.lock().unwrap();
        regions.rects = rects;
        regions.viewport = (width, height);
    }

    pub fn suppress(&self, suppressed: bool) {
        self.suppressed.store(suppressed, Ordering::Relaxed);
    }

    fn hits(&self) -> bool {
        if self.suppressed.load(Ordering::Relaxed) {
            return false;
        }
        let regions = self.regions.lock().unwrap();
        if regions.rects.is_empty() {
            return false;
        }
        if drag_captures_cursor(&regions.rects, regions.viewport) {
            return true;
        }
        macos_windows::cursor_position().is_some_and(|point| {
            hit_test(
                &regions.rects,
                regions.viewport,
                regions.origin,
                regions.size,
                pointer_pixels(point, regions.scale),
            )
        })
    }
}

pub fn configure(window: &WebviewWindow, input: Arc<OverlayInput>) -> tauri::Result<()> {
    window.set_ignore_cursor_events(true)?;
    window.set_visible_on_all_workspaces(true)?;
    window.show()?;
    let origin = window.inner_position()?;
    let size = window.inner_size()?;
    let scale = window.scale_factor()?;
    {
        let mut regions = input.regions.lock().unwrap();
        regions.origin = origin.into();
        regions.size = (size.width as i32, size.height as i32);
        regions.scale = scale;
    }
    let events = input.clone();
    window.on_window_event(move |event| {
        let mut regions = events.regions.lock().unwrap();
        match event {
            WindowEvent::Moved(position) => regions.origin = (*position).into(),
            WindowEvent::Resized(size) => regions.size = (size.width as i32, size.height as i32),
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
                ..
            } => {
                let ratio = scale_factor / regions.scale;
                let (x, y) = regions.origin;
                regions.origin = pointer_pixels((x as f64, y as f64), ratio);
                regions.scale = *scale_factor;
                regions.size = (new_inner_size.width as i32, new_inner_size.height as i32);
            }
            WindowEvent::Destroyed => events.destroyed.store(true, Ordering::Relaxed),
            _ => {}
        }
    });
    let window = window.clone();
    thread::spawn(move || {
        let mut previous_hit = false;
        while !input.destroyed.load(Ordering::Relaxed) {
            let hit = input.hits();
            if hit != previous_hit {
                if window.set_ignore_cursor_events(!hit).is_err() {
                    break;
                }
                previous_hit = hit;
            }
            thread::sleep(Duration::from_millis(30));
        }
    });
    Ok(())
}
