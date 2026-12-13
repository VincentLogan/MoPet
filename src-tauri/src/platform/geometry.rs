use crate::InputRect;

pub fn drag_captures_cursor(regions: &[InputRect], viewport: (u32, u32)) -> bool {
    let [region] = regions else {
        return false;
    };
    region.x == 0
        && region.y == 0
        && region.width > 0
        && region.height > 0
        && (region.width as u32, region.height as u32) == viewport
}

pub fn hit_test(
    regions: &[InputRect],
    viewport: (u32, u32),
    origin: (i32, i32),
    physical_size: (i32, i32),
    cursor: (i32, i32),
) -> bool {
    let (width, height) = physical_size;
    let (view_width, view_height) = viewport;
    let x = i64::from(cursor.0) - i64::from(origin.0);
    let y = i64::from(cursor.1) - i64::from(origin.1);
    if !(0..i64::from(width)).contains(&x)
        || !(0..i64::from(height)).contains(&y)
        || view_width == 0
        || view_height == 0
    {
        return false;
    }
    let scale_x = f64::from(width) / f64::from(view_width);
    let scale_y = f64::from(height) / f64::from(view_height);
    regions.iter().any(|rect| {
        rect.width > 0
            && rect.height > 0
            && x >= (f64::from(rect.x) * scale_x).floor() as i64
            && x < (f64::from(rect.x.saturating_add(rect.width)) * scale_x).ceil() as i64
            && y >= (f64::from(rect.y) * scale_y).floor() as i64
            && y < (f64::from(rect.y.saturating_add(rect.height)) * scale_y).ceil() as i64
    })
}

#[cfg(any(target_os = "macos", test))]
pub fn pointer_pixels(point: (f64, f64), scale: f64) -> (i32, i32) {
    (
        (point.0 * scale).floor() as i32,
        (point.1 * scale).floor() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_pointer_hits_the_same_rect_on_standard_and_retina_displays() {
        let rects = [InputRect {
            x: 10,
            y: 5,
            width: 20,
            height: 10,
        }];
        for scale in [1.0, 2.0] {
            let origin = pointer_pixels((-100.0, 24.0), scale);
            let size = pointer_pixels((800.0, 600.0), scale);
            let hits = |point| {
                hit_test(
                    &rects,
                    (800, 600),
                    origin,
                    size,
                    pointer_pixels(point, scale),
                )
            };
            assert!(hits((-90.0, 29.0)));
            assert!(hits((-70.01, 38.99)));
            assert!(!hits((-90.01, 29.0)));
            assert!(!hits((-70.0, 29.0)));
            assert!(!hits((-90.0, 39.0)));
        }
    }

    #[test]
    fn scales_regions_outwards_and_clips_to_the_client() {
        let rect = InputRect {
            x: 31,
            y: 71,
            width: 19,
            height: 25,
        };
        for scale in [1.0_f64, 1.25, 1.5, 1.6, 2.0] {
            let origin = (-620, 65);
            let size = ((1000.0 * scale) as i32, (800.0 * scale) as i32);
            let left = origin.0 + (31.0 * scale).floor() as i32;
            let top = origin.1 + (71.0 * scale).floor() as i32;
            let right = origin.0 + (50.0 * scale).ceil() as i32;
            let hit = |rects, cursor| hit_test(rects, (1000, 800), origin, size, cursor);
            assert!(hit(std::slice::from_ref(&rect), (left, top)));
            assert!(hit(std::slice::from_ref(&rect), (right - 1, top)));
            assert!(!hit(std::slice::from_ref(&rect), (right, top)));
            assert!(!hit(&[], (left, top)));
            let drag = InputRect {
                x: 0,
                y: 0,
                width: 1000,
                height: 800,
            };
            assert!(drag_captures_cursor(
                std::slice::from_ref(&drag),
                (1000, 800)
            ));
            assert!(!drag_captures_cursor(
                std::slice::from_ref(&rect),
                (1000, 800)
            ));
            assert!(hit(
                std::slice::from_ref(&drag),
                (origin.0 + size.0 - 1, origin.1 + size.1 - 1)
            ));
            assert!(!hit(
                std::slice::from_ref(&drag),
                (origin.0 + size.0, origin.1)
            ));
        }
    }
}
