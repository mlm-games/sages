use repose_canvas::Canvas;
use repose_core::prelude::*;

use sages_core::qr_login::QrMatrix;

pub fn qr_code_image(
    matrix: QrMatrix,
    content_description: &'static str,
    modifier: Modifier,
) -> View {
    let size = matrix.size;
    Canvas(
        modifier
            .aspect_ratio(1.0)
            .background(Color::WHITE)
            .clip_rounded(Dp(16.0))
            .padding(Dp(16.0))
            .semantics(Semantics {
                role: Role::Image,
                label: Some(content_description.to_string()),
                ..Default::default()
            }),
        move |scope| {
            if size == 0 {
                return;
            }
            let size_f = size as f32;
            let cell = scope.size.height.min(scope.size.width) / size_f;
            let origin_x = (scope.size.width - cell * size_f) / 2.0;
            let origin_y = (scope.size.height - cell * size_f) / 2.0;
            for y in 0..size {
                for x in 0..size {
                    if matrix.modules[(y * size + x) as usize] == 0 {
                        continue;
                    }
                    scope.draw_rect(
                        Rect {
                            x: origin_x + x as f32 * cell,
                            y: origin_y + y as f32 * cell,
                            w: cell + 0.35,
                            h: cell + 0.35,
                        },
                        Color::BLACK,
                        Px(0.0),
                    );
                }
            }
        },
    )
}
