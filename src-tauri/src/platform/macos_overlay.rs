use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use tauri::WebviewWindow;

use super::geometry::{drag_captures_cursor, hit_test};
use crate::InputRect;

#[derive(Clone, Default)]
struct Regions {
    rects: Vec<InputRect>,
    viewport: (u32, u32),
}

#[derive(Default)]
pub struct OverlayInput {
    regions: Mutex<Regions>,
    suppressed: AtomicBool,
}

impl OverlayInput {
    pub fn set_regions(&self, rects: Vec<InputRect>, width: u32, height: u32) {
        *self.regions.lock().unwrap() = Regions {
            rects,
            viewport: (width, height),
        };
    }

    pub fn suppress(&self, suppressed: bool) {
        self.suppressed.store(suppressed, Ordering::Relaxed);
    }

    fn hits(&self, window: &WebviewWindow) -> tauri::Result<bool> {
        let regions = self.regions.lock().unwrap().clone();
        if self.suppressed.load(Ordering::Relaxed) || regions.rects.is_empty() {
            return Ok(false);
        }
        if drag_captures_cursor(&regions.rects, regions.viewport) {
            return Ok(true);
        }
        // Tao reports the primary display pointer and overlay viewport in physical pixels.
        let cursor = window.cursor_position()?;
        let origin = window.inner_position()?;
        let size = window.inner_size()?;
        Ok(hit_test(
            &regions.rects,
            regions.viewport,
            (origin.x, origin.y),
            (size.width as i32, size.height as i32),
            (cursor.x.floor() as i32, cursor.y.floor() as i32),
        ))
    }
}

pub fn configure(window: &WebviewWindow, input: Arc<OverlayInput>) -> tauri::Result<()> {
    window.set_ignore_cursor_events(true)?;
    window.set_visible_on_all_workspaces(true)?;
    window.show()?;
    let window = window.clone();
    thread::spawn(move || {
        let mut previous_hit = false;
        while let Ok(visible) = window.is_visible() {
            let hit = visible && input.hits(&window).unwrap_or(false);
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
