//! Native note layout and visible raster requests. No IO, Tauri or pixel buffers.
use crate::viewport_board_runtime::BoardContext;
use board_text::{FONT_SIZE, TextTileRequest};
use renderer_wgpu::{
    BOARD_TEXT_MAX_TILES, BOARD_TEXT_TILE_EDGE, BoardTextTile, SceneAsset, board_text_tiles_fit,
};
use std::{collections::HashMap, sync::Arc};
use viewport_engine::Camera;

const LOGICAL_WIDTH: f64 = 320.0;
const MIN_SCALE: f64 = 1.0 / 64.0;
const MIN_GLYPH_CSS: f64 = 4.0;
const TILE_INTERIOR: f64 = (BOARD_TEXT_TILE_EDGE - 2) as f64;

pub struct Content {
    pub text: Arc<str>,
    hash: blake3::Hash,
}
impl Content {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            hash: blake3::hash(text.as_bytes()),
        }
    }
}
#[derive(Clone)]
pub struct Tile {
    pub gpu: BoardTextTile,
    pub request: TextTileRequest,
}
pub struct Plan {
    pub scope: u128,
    pub tiles: Vec<Tile>,
    pub reduced: bool,
}

pub fn scope(context: BoardContext) -> u128 {
    let mut hash = blake3::Hasher::new();
    hash.update(context.id.as_bytes());
    hash.update(&context.revision.to_le_bytes());
    hash.update(&context.scope_generation.to_le_bytes());
    digest_key(hash.finalize())
}
fn digest_key(hash: blake3::Hash) -> u128 {
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&hash.as_bytes()[..16]);
    u128::from_le_bytes(bytes)
}

/// Notes scale as complete objects: 16-unit text in a 320-unit logical width, with wrapping fixed
/// in that logical width. Resizing the world rectangle scales the text; no persisted schema changes.
pub fn plan(
    document: BoardContext,
    camera: Camera,
    light: bool,
    assets: &[SceneAsset],
    content: &HashMap<u128, Content>,
) -> Result<Plan, String> {
    let scope = scope(document);
    for reduction in 0..12 {
        if let Some(tiles) = candidate(scope, camera, light, assets, content, reduction) {
            let descriptors = tiles.iter().map(|tile| tile.gpu).collect::<Vec<_>>();
            if board_text_tiles_fit(&descriptors) {
                return Ok(Plan {
                    scope,
                    tiles,
                    reduced: reduction > 0,
                });
            }
        }
    }
    Err("visible note text exceeds texture capacity".into())
}

fn candidate(
    scope: u128,
    camera: Camera,
    light: bool,
    assets: &[SceneAsset],
    content: &HashMap<u128, Content>,
    reduction: i32,
) -> Option<Vec<Tile>> {
    let mut tiles = Vec::new();
    for (index, asset) in assets.iter().enumerate() {
        let Some(content) = content
            .get(&asset.asset_key)
            .filter(|content| !content.text.is_empty())
        else {
            continue;
        };
        let Some(rect) = asset.canvas_rect else { continue };
        if fully_covered(
            rect,
            asset.canvas_rotation_degrees,
            [0.0, 0.0, 1.0, 1.0],
            &assets[index + 1..],
        ) {
            continue;
        }
        let css_scale = rect[2] / LOGICAL_WIDTH * camera.zoom();
        if css_scale * f64::from(FONT_SIZE) < MIN_GLYPH_CSS {
            continue;
        }
        let scale = (css_scale * f64::from(camera.dpi_scale))
            .log2()
            .ceil()
            .exp2()
            .min(32.0);
        let scale = (scale * 2_f64.powi(-reduction)).max(MIN_SCALE);
        let logical_height = rect[3] / rect[2] * LOGICAL_WIDTH;
        let note_size = [LOGICAL_WIDTH, logical_height.clamp(1.0, 1.0e9)];
        let bounds = visible_bounds(camera, rect, asset.canvas_rotation_degrees, note_size);
        let Some([x0, y0, x1, y1]) = bounds else { continue };
        let start = [
            (x0 * scale / TILE_INTERIOR).floor(),
            (y0 * scale / TILE_INTERIOR).floor(),
        ];
        let end = [
            (x1 * scale / TILE_INTERIOR).ceil(),
            (y1 * scale / TILE_INTERIOR).ceil(),
        ];
        // Stop before iterating an enormous region. Coarser candidates remain bounded too.
        if (end[0] - start[0]) * (end[1] - start[1]) > f64::from(u32::try_from(BOARD_TEXT_MAX_TILES).ok()?) {
            return None;
        }
        for row in tile_index(start[1])?..tile_index(end[1])? {
            for column in tile_index(start[0])?..tile_index(end[0])? {
                let origin = [f64::from(column) * TILE_INTERIOR, f64::from(row) * TILE_INTERIOR];
                let extent = [
                    note_size[0].mul_add(scale, -origin[0]).min(TILE_INTERIOR),
                    note_size[1].mul_add(scale, -origin[1]).min(TILE_INTERIOR),
                ];
                if extent.iter().any(|edge| *edge <= 0.0) {
                    continue;
                }
                let left = origin[0] / scale / LOGICAL_WIDTH;
                let top = origin[1] / scale / logical_height;
                let local = [
                    left,
                    top,
                    (extent[0] / scale / LOGICAL_WIDTH).min(1.0 - left),
                    (extent[1] / scale / logical_height).min(1.0 - top),
                ];
                if fully_covered(rect, asset.canvas_rotation_degrees, local, &assets[index + 1..]) {
                    continue;
                }
                let tile = make_tile(
                    scope,
                    asset.asset_key,
                    content,
                    note_size,
                    origin,
                    extent,
                    scale,
                    local,
                    light,
                );
                tiles.push(tile);
                if tiles.len() > BOARD_TEXT_MAX_TILES {
                    return None;
                }
            }
        }
    }
    Some(tiles)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the finite nonnegative integral value is checked against u32 before conversion"
)]
fn tile_index(value: f64) -> Option<u32> {
    (value.is_finite() && (0.0..=f64::from(u32::MAX)).contains(&value) && value.fract() == 0.0)
        .then_some(value as u32)
}

fn visible_bounds(camera: Camera, rect: [f64; 4], rotation: f64, note_size: [f64; 2]) -> Option<[f64; 4]> {
    let bounds = camera.world_bounds();
    let mut local = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for point in [
        [bounds.min_x, bounds.min_y],
        [bounds.max_x, bounds.min_y],
        [bounds.min_x, bounds.max_y],
        [bounds.max_x, bounds.max_y],
    ] {
        let point = local_point(point, rect, rotation);
        local[0] = local[0].min(point[0]);
        local[1] = local[1].min(point[1]);
        local[2] = local[2].max(point[0]);
        local[3] = local[3].max(point[1]);
    }
    let ratio = LOGICAL_WIDTH / rect[2];
    local = [
        (local[0] * ratio).max(0.0),
        (local[1] * ratio).max(0.0),
        (local[2] * ratio).min(note_size[0]),
        (local[3] * ratio).min(note_size[1]),
    ];
    (local[0] < local[2] && local[1] < local[3]).then_some(local)
}
fn local_point(point: [f64; 2], rect: [f64; 4], rotation: f64) -> [f64; 2] {
    if rotation == 0.0 {
        return [point[0] - rect[0], point[1] - rect[1]];
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let dx = rect[2].mul_add(-0.5, point[0] - rect[0]);
    let dy = rect[3].mul_add(-0.5, point[1] - rect[1]);
    [
        rect[2].mul_add(0.5, cos.mul_add(dx, sin * dy)),
        rect[3].mul_add(0.5, (-sin).mul_add(dx, cos * dy)),
    ]
}

#[cfg(test)]
#[path = "viewport-note-plan-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "viewport-note-plan-tests.rs"]
pub mod tests;
fn fully_covered(rect: [f64; 4], rotation: f64, local: [f64; 4], later: &[SceneAsset]) -> bool {
    let (sin, cos) = rotation.to_radians().sin_cos();
    let corners = [
        [local[0], local[1]],
        [local[0] + local[2], local[1]],
        [local[0], local[1] + local[3]],
        [local[0] + local[2], local[1] + local[3]],
    ]
    .map(|p| {
        let dx = (p[0] - 0.5) * rect[2];
        let dy = (p[1] - 0.5) * rect[3];
        [
            rect[2].mul_add(0.5, cos.mul_add(dx, -sin * dy) + rect[0]),
            rect[3].mul_add(0.5, sin.mul_add(dx, cos * dy) + rect[1]),
        ]
    });
    later.iter().any(|asset| {
        asset.canvas_rect.is_some_and(|rect| {
            corners.iter().all(|&point| {
                let point = local_point(point, rect, asset.canvas_rotation_degrees);
                point[0] >= 0.0 && point[1] >= 0.0 && point[0] <= rect[2] && point[1] <= rect[3]
            })
        })
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "tile identity binds independent document, layout, region and theme fields"
)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "raster bounds are 126 pixels, logical dimensions at most 1e9 and scale 1/64..32; only the raster API uses f32"
)]
fn make_tile(
    scope: u128,
    node_key: u128,
    content: &Content,
    note_size: [f64; 2],
    origin: [f64; 2],
    extent: [f64; 2],
    scale: f64,
    local_rect: [f64; 4],
    light: bool,
) -> Tile {
    let size_px = extent.map(|edge| edge.ceil() as u16 + 2);
    let note_size = note_size.map(|value| value as f32);
    let scale = scale as f32;
    let foreground = if light { [37; 3] } else { [232; 3] };
    let mut hash = blake3::Hasher::new();
    hash.update(&scope.to_le_bytes());
    hash.update(&node_key.to_le_bytes());
    hash.update(content.hash.as_bytes());
    for v in note_size {
        hash.update(&v.to_le_bytes());
    }
    for v in origin {
        hash.update(&v.to_le_bytes());
    }
    for v in local_rect {
        hash.update(&v.to_le_bytes());
    }
    for v in size_px {
        hash.update(&v.to_le_bytes());
    }
    hash.update(&scale.to_le_bytes());
    hash.update(&foreground);
    let key = digest_key(hash.finalize());
    Tile {
        gpu: BoardTextTile {
            key,
            node_key,
            local_rect,
            size_px,
        },
        request: TextTileRequest {
            key,
            text: Arc::clone(&content.text),
            note_size,
            origin_px: origin.map(|v| v - 1.0),
            scale,
            size_px,
            foreground,
        },
    }
}
