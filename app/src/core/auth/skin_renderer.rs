use crate::core::auth::skins::SkinVariant;
use image::{Rgba, RgbaImage};
use std::f32::consts::PI;

/// Camera parameters for the 3D Minecraft player preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewCamera {
    /// Horizontal orbit angle in degrees (0 = facing viewer, negative = turn right to show front-left).
    pub yaw_deg: f32,
    /// Vertical orbit angle in degrees (positive = looking slightly from above).
    pub pitch_deg: f32,
    /// Zoom multiplier (1.0 = default fit).
    pub zoom: f32,
}

impl Default for PreviewCamera {
    fn default() -> Self {
        Self {
            yaw_deg: Self::FRONT_YAW,
            pitch_deg: Self::FRONT_PITCH,
            zoom: Self::DEFAULT_ZOOM,
        }
    }
}

impl PreviewCamera {
    pub const DEFAULT_ZOOM: f32 = 0.88;
    pub const FRONT_YAW: f32 = -26.0;
    pub const FRONT_PITCH: f32 = 12.0;
    pub const BACK_YAW: f32 = 154.0;
    pub const BACK_PITCH: f32 = 12.0;

    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        self.yaw_deg = normalize_angle_deg(self.yaw_deg + delta_x * 0.65);
        self.pitch_deg = (self.pitch_deg + delta_y * 0.5).clamp(-75.0, 75.0);
    }

    pub fn adjust_zoom(&mut self, steps: f32) {
        self.zoom = (self.zoom * (1.0 + steps * 0.12)).clamp(0.55, 2.25);
    }

    /// Interpolates yaw and pitch along the shortest angular path while preserving `zoom`.
    pub fn lerp_angles(from: Self, target_yaw: f32, target_pitch: f32, t: f32) -> Self {
        let clamped = t.clamp(0.0, 1.0);
        let dy = shortest_angle_delta_deg(from.yaw_deg, target_yaw);
        let dp = target_pitch - from.pitch_deg;
        Self {
            yaw_deg: normalize_angle_deg(from.yaw_deg + dy * clamped),
            pitch_deg: (from.pitch_deg + dp * clamped).clamp(-75.0, 75.0),
            zoom: from.zoom,
        }
    }
}

pub fn normalize_angle_deg(deg: f32) -> f32 {
    let mut a = deg.rem_euclid(360.0);
    if a > 180.0 {
        a -= 360.0;
    }
    a
}

pub fn shortest_angle_delta_deg(from_deg: f32, to_deg: f32) -> f32 {
    normalize_angle_deg(to_deg - from_deg)
}

/// Output RGBA8 frame buffer ready for `slint::Image::from_rgba8`.
#[derive(Debug, Clone)]
pub struct RenderedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Lightweight pure-Rust 3D software rasterizer for Minecraft skins, capes, and Elytra.
/// Uses perspective-correct nearest-neighbor texture sampling so Minecraft pixel art stays crisp.
pub struct SkinPreviewRenderer;

impl SkinPreviewRenderer {
    pub fn render(
        width: u32,
        height: u32,
        skin: &RgbaImage,
        variant: SkinVariant,
        cape: Option<&RgbaImage>,
        preview_elytra: bool,
        camera: PreviewCamera,
    ) -> RenderedFrame {
        let w = width.max(1) as usize;
        let h = height.max(1) as usize;
        let mut color_buf = vec![0u8; w * h * 4];
        let mut depth_buf = vec![f32::INFINITY; w * h];

        let is_legacy = skin.height() == 32;
        let legacy_opaque_hat =
            is_legacy && (0..32).all(|y| (32..64).all(|x| skin.get_pixel(x, y).0[3] >= 128));

        let mut opaque_tris: Vec<Triangle> = Vec::with_capacity(140);
        let mut overlay_tris: Vec<Triangle> = Vec::with_capacity(140);

        let arm_w = match variant {
            SkinVariant::Classic => 4.0,
            SkinVariant::Slim => 3.0,
        };
        let arm_center_x = 4.0 + arm_w * 0.5;

        // Character coordinate system (Minecraft pixel units, centered around y = 0):
        // Head: y in [6, 14], Body: y in [-6, 6], Legs: y in [-18, -6]
        // Player faces +Z. Player's right is -X, player's left is +X.

        // 1. Head & Hat
        push_skin_box(
            &mut opaque_tris,
            BoxSpec {
                center: Vec3::new(0.0, 10.0, 0.0),
                size: Vec3::new(8.0, 8.0, 8.0),
                tx: 0.0,
                ty: 0.0,
                uv_size: (8.0, 8.0, 8.0),
                mirror_x: false,
                rot: Vec3::ZERO,
                pivot: Vec3::new(0.0, 6.0, 0.0),
                tex_id: TexId::Skin,
            },
        );
        if !legacy_opaque_hat {
            push_skin_box(
                &mut overlay_tris,
                BoxSpec {
                    center: Vec3::new(0.0, 10.0, 0.0),
                    size: Vec3::new(9.0, 9.0, 9.0),
                    tx: 32.0,
                    ty: 0.0,
                    uv_size: (8.0, 8.0, 8.0),
                    mirror_x: false,
                    rot: Vec3::ZERO,
                    pivot: Vec3::new(0.0, 6.0, 0.0),
                    tex_id: TexId::Skin,
                },
            );
        }

        // 2. Body & Jacket
        push_skin_box(
            &mut opaque_tris,
            BoxSpec {
                center: Vec3::new(0.0, 0.0, 0.0),
                size: Vec3::new(8.0, 12.0, 4.0),
                tx: 16.0,
                ty: 16.0,
                uv_size: (8.0, 12.0, 4.0),
                mirror_x: false,
                rot: Vec3::ZERO,
                pivot: Vec3::ZERO,
                tex_id: TexId::Skin,
            },
        );
        if !is_legacy {
            push_skin_box(
                &mut overlay_tris,
                BoxSpec {
                    center: Vec3::new(0.0, 0.0, 0.0),
                    size: Vec3::new(8.5, 12.5, 4.5),
                    tx: 16.0,
                    ty: 32.0,
                    uv_size: (8.0, 12.0, 4.0),
                    mirror_x: false,
                    rot: Vec3::ZERO,
                    pivot: Vec3::ZERO,
                    tex_id: TexId::Skin,
                },
            );
        }

        // 3. Right Arm (-X) & Sleeve
        push_skin_box(
            &mut opaque_tris,
            BoxSpec {
                center: Vec3::new(-arm_center_x, 0.0, 0.0),
                size: Vec3::new(arm_w, 12.0, 4.0),
                tx: 40.0,
                ty: 16.0,
                uv_size: (arm_w, 12.0, 4.0),
                mirror_x: false,
                rot: Vec3::new(0.0, 0.0, -0.04),
                pivot: Vec3::new(-arm_center_x, 5.0, 0.0),
                tex_id: TexId::Skin,
            },
        );
        if !is_legacy {
            push_skin_box(
                &mut overlay_tris,
                BoxSpec {
                    center: Vec3::new(-arm_center_x, 0.0, 0.0),
                    size: Vec3::new(arm_w + 0.5, 12.5, 4.5),
                    tx: 40.0,
                    ty: 32.0,
                    uv_size: (arm_w, 12.0, 4.0),
                    mirror_x: false,
                    rot: Vec3::new(0.0, 0.0, -0.04),
                    pivot: Vec3::new(-arm_center_x, 5.0, 0.0),
                    tex_id: TexId::Skin,
                },
            );
        }

        // 4. Left Arm (+X) & Sleeve
        push_skin_box(
            &mut opaque_tris,
            BoxSpec {
                center: Vec3::new(arm_center_x, 0.0, 0.0),
                size: Vec3::new(arm_w, 12.0, 4.0),
                tx: if is_legacy { 40.0 } else { 32.0 },
                ty: if is_legacy { 16.0 } else { 48.0 },
                uv_size: (arm_w, 12.0, 4.0),
                mirror_x: is_legacy,
                rot: Vec3::new(0.0, 0.0, 0.04),
                pivot: Vec3::new(arm_center_x, 5.0, 0.0),
                tex_id: TexId::Skin,
            },
        );
        if !is_legacy {
            push_skin_box(
                &mut overlay_tris,
                BoxSpec {
                    center: Vec3::new(arm_center_x, 0.0, 0.0),
                    size: Vec3::new(arm_w + 0.5, 12.5, 4.5),
                    tx: 48.0,
                    ty: 48.0,
                    uv_size: (arm_w, 12.0, 4.0),
                    mirror_x: false,
                    rot: Vec3::new(0.0, 0.0, 0.04),
                    pivot: Vec3::new(arm_center_x, 5.0, 0.0),
                    tex_id: TexId::Skin,
                },
            );
        }

        // 5. Right Leg (-X) & Pants
        push_skin_box(
            &mut opaque_tris,
            BoxSpec {
                center: Vec3::new(-2.0, -12.0, 0.0),
                size: Vec3::new(4.0, 12.0, 4.0),
                tx: 0.0,
                ty: 16.0,
                uv_size: (4.0, 12.0, 4.0),
                mirror_x: false,
                rot: Vec3::ZERO,
                pivot: Vec3::new(-2.0, -6.0, 0.0),
                tex_id: TexId::Skin,
            },
        );
        if !is_legacy {
            push_skin_box(
                &mut overlay_tris,
                BoxSpec {
                    center: Vec3::new(-2.0, -12.0, 0.0),
                    size: Vec3::new(4.5, 12.5, 4.5),
                    tx: 0.0,
                    ty: 32.0,
                    uv_size: (4.0, 12.0, 4.0),
                    mirror_x: false,
                    rot: Vec3::ZERO,
                    pivot: Vec3::new(-2.0, -6.0, 0.0),
                    tex_id: TexId::Skin,
                },
            );
        }

        // 6. Left Leg (+X) & Pants
        push_skin_box(
            &mut opaque_tris,
            BoxSpec {
                center: Vec3::new(2.0, -12.0, 0.0),
                size: Vec3::new(4.0, 12.0, 4.0),
                tx: if is_legacy { 0.0 } else { 16.0 },
                ty: if is_legacy { 16.0 } else { 48.0 },
                uv_size: (4.0, 12.0, 4.0),
                mirror_x: is_legacy,
                rot: Vec3::ZERO,
                pivot: Vec3::new(2.0, -6.0, 0.0),
                tex_id: TexId::Skin,
            },
        );
        if !is_legacy {
            push_skin_box(
                &mut overlay_tris,
                BoxSpec {
                    center: Vec3::new(2.0, -12.0, 0.0),
                    size: Vec3::new(4.5, 12.5, 4.5),
                    tx: 0.0,
                    ty: 48.0,
                    uv_size: (4.0, 12.0, 4.0),
                    mirror_x: false,
                    rot: Vec3::ZERO,
                    pivot: Vec3::new(2.0, -6.0, 0.0),
                    tex_id: TexId::Skin,
                },
            );
        }

        // 7. Cape OR Elytra (mutually exclusive — never overlap)
        // For Elytra, use the cape PNG's dedicated Elytra UV region (22..46, 0..22) whenever
        // present; fall back to the default vanilla Elytra texture only when no cape is selected
        // or the cape PNG has no Elytra texture region painted. Never duplicate the cape front.
        let default_elytra_buf;
        let cape_tex: Option<&RgbaImage> = if preview_elytra {
            match cape {
                Some(c) if cape_has_elytra_pixels(c) => Some(c),
                _ => {
                    default_elytra_buf = default_elytra_texture();
                    Some(&default_elytra_buf)
                }
            }
        } else {
            cape
        };

        let mut elytra_tris: Vec<Triangle> = Vec::new();
        if preview_elytra {
            push_elytra_wings(&mut elytra_tris, cape_tex);
        } else if cape_tex.is_some() {
            // Cape (10x16x1) hanging from upper back, tilted slightly backward
            push_cape_box(&mut opaque_tris);
        }

        // Build camera transform
        let yaw = camera.yaw_deg * (PI / 180.0);
        let pitch = camera.pitch_deg * (PI / 180.0);
        let cam_dist = 56.0 / camera.zoom;
        let fov_rad = 34.0 * (PI / 180.0);
        let focal = (h as f32 * 0.5) / (fov_rad * 0.5).tan();
        let center_y_offset = -1.8; // Vertically center head-to-feet [-18..14]

        let light_dir = Vec3::new(-0.35, 0.65, 0.68).normalize();

        let project_vertex = |v: Vec3| -> (Vec3, Vec3) {
            let shifted = Vec3::new(v.x, v.y - center_y_offset, v.z);
            let ry = shifted.rotate_y(yaw);
            let rx = ry.rotate_x(pitch);
            // Camera sits at +Z looking toward origin; view_z > 0 means in front of camera
            let view_z = cam_dist - rx.z;
            let inv_z = 1.0 / view_z.max(0.5);
            let sx = (w as f32) * 0.5 + rx.x * focal * inv_z;
            let sy = (h as f32) * 0.5 - rx.y * focal * inv_z;
            (Vec3::new(sx, sy, view_z), rx)
        };

        // Pass 1: Opaque base geometry
        for tri in &opaque_tris {
            rasterize_triangle(
                tri,
                &project_vertex,
                light_dir,
                skin,
                cape_tex,
                w,
                h,
                &mut color_buf,
                &mut depth_buf,
                true,
                false,
            );
        }

        // Pass 1b: Elytra cutout geometry (alpha-tested with backface culling & depth writes,
        // matching Minecraft's ElytraLayer / ElytraModel rendering)
        for tri in &elytra_tris {
            rasterize_triangle(
                tri,
                &project_vertex,
                light_dir,
                skin,
                cape_tex,
                w,
                h,
                &mut color_buf,
                &mut depth_buf,
                true,
                true,
            );
        }

        // Pass 2: Outer skin layers (sorted back-to-front for clean alpha compositing, no backface culling)
        let mut sorted_overlays: Vec<(f32, &Triangle)> = overlay_tris
            .iter()
            .map(|tri| {
                let z0 = project_vertex(tri.v[0]).0.z;
                let z1 = project_vertex(tri.v[1]).0.z;
                let z2 = project_vertex(tri.v[2]).0.z;
                ((z0 + z1 + z2) / 3.0, tri)
            })
            .collect();
        sorted_overlays.sort_by(|a, b| b.0.total_cmp(&a.0));

        for (_, tri) in sorted_overlays {
            rasterize_triangle(
                tri,
                &project_vertex,
                light_dir,
                skin,
                cape_tex,
                w,
                h,
                &mut color_buf,
                &mut depth_buf,
                false,
                true,
            );
        }

        RenderedFrame {
            width: w as u32,
            height: h as u32,
            rgba: color_buf,
        }
    }
}

/// Renders a crisp 2D full-body front preview (16x32 pixel art scaled 2x -> 32x64) for the skin library cards.
pub fn render_skin_card_thumbnail(skin: &RgbaImage, variant: SkinVariant) -> RenderedFrame {
    let mut canvas = RgbaImage::from_pixel(16, 32, Rgba([0, 0, 0, 0]));
    let is_legacy = skin.height() == 32;
    let legacy_opaque_hat =
        is_legacy && (0..32).all(|y| (32..64).all(|x| skin.get_pixel(x, y).0[3] >= 128));
    let arm_w = match variant {
        SkinVariant::Classic => 4,
        SkinVariant::Slim => 3,
    };

    // Head front (8x8) at (4, 0)
    blit_region(&mut canvas, skin, 8, 8, 8, 8, 4, 0, false, true);
    if !legacy_opaque_hat {
        blit_region(&mut canvas, skin, 40, 8, 8, 8, 4, 0, false, false);
    }

    // Body front (8x12) at (4, 8)
    blit_region(&mut canvas, skin, 20, 20, 8, 12, 4, 8, false, true);
    if !is_legacy {
        blit_region(&mut canvas, skin, 20, 36, 8, 12, 4, 8, false, false);
    }

    // Right arm front (viewer left) at (4 - arm_w, 8)
    let right_arm_x = 4 - arm_w;
    blit_region(
        &mut canvas,
        skin,
        44,
        20,
        arm_w,
        12,
        right_arm_x,
        8,
        false,
        true,
    );
    if !is_legacy {
        blit_region(
            &mut canvas,
            skin,
            44,
            36,
            arm_w,
            12,
            right_arm_x,
            8,
            false,
            false,
        );
    }

    // Left arm front (viewer right) at (12, 8)
    if is_legacy {
        blit_region(&mut canvas, skin, 44, 20, arm_w, 12, 12, 8, true, true);
    } else {
        blit_region(&mut canvas, skin, 36, 52, arm_w, 12, 12, 8, false, true);
        blit_region(&mut canvas, skin, 52, 52, arm_w, 12, 12, 8, false, false);
    }

    // Right leg front (viewer left) at (4, 20)
    blit_region(&mut canvas, skin, 4, 20, 4, 12, 4, 20, false, true);
    if !is_legacy {
        blit_region(&mut canvas, skin, 4, 36, 4, 12, 4, 20, false, false);
    }

    // Left leg front (viewer right) at (8, 20)
    if is_legacy {
        blit_region(&mut canvas, skin, 4, 20, 4, 12, 8, 20, true, true);
    } else {
        blit_region(&mut canvas, skin, 20, 52, 4, 12, 8, 20, false, true);
        blit_region(&mut canvas, skin, 4, 52, 4, 12, 8, 20, false, false);
    }

    RenderedFrame {
        width: canvas.width(),
        height: canvas.height(),
        rgba: canvas.into_raw(),
    }
}

/// Crops the front 10x16 cape face (proportionally scaled for HD capes) for UI preview.
pub fn render_cape_thumbnail(cape: &RgbaImage) -> RenderedFrame {
    let scale_x = (cape.width() / 64).max(1);
    let scale_y = (cape.height() / 32).max(1);
    let sx = scale_x;
    let sy = scale_y;
    let sw = (10 * scale_x).min(cape.width().saturating_sub(sx)).max(1);
    let sh = (16 * scale_y).min(cape.height().saturating_sub(sy)).max(1);
    let cropped = image::imageops::crop_imm(cape, sx, sy, sw, sh).to_image();
    RenderedFrame {
        width: cropped.width(),
        height: cropped.height(),
        rgba: cropped.into_raw(),
    }
}

/// Generates a clean neutral white mannequin skin used only while the real skin is loading.
pub fn placeholder_mannequin_skin() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0]));
    let white = Rgba([242, 242, 242, 255]);
    let mut fill = |x: u32, y: u32, w: u32, h: u32| {
        for py in y..(y + h).min(64) {
            for px in x..(x + w).min(64) {
                img.put_pixel(px, py, white);
            }
        }
    };
    // Base-layer regions only (outer layers stay transparent so the mannequin silhouette stays clean)
    fill(0, 0, 32, 16); // Head
    fill(16, 16, 24, 16); // Body
    fill(40, 16, 16, 16); // Right arm
    fill(32, 48, 16, 16); // Left arm
    fill(0, 16, 16, 16); // Right leg
    fill(16, 48, 16, 16); // Left leg
    img
}

#[allow(clippy::too_many_arguments)]
fn blit_region(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    sx: u32,
    sy: u32,
    w: u32,
    h: u32,
    dx: u32,
    dy: u32,
    mirror_x: bool,
    force_opaque: bool,
) {
    for row in 0..h {
        for col in 0..w {
            let src_x = sx + if mirror_x { w - 1 - col } else { col };
            let src_y = sy + row;
            if src_x >= src.width() || src_y >= src.height() {
                continue;
            }
            let mut p = *src.get_pixel(src_x, src_y);
            if force_opaque {
                p.0[3] = 255;
            }
            if p.0[3] == 0 {
                continue;
            }
            let dst_x = dx + col;
            let dst_y = dy + row;
            if dst_x >= dst.width() || dst_y >= dst.height() {
                continue;
            }
            let bg = *dst.get_pixel(dst_x, dst_y);
            dst.put_pixel(dst_x, dst_y, blend_rgba(bg, p));
        }
    }
}

fn blend_rgba(bg: Rgba<u8>, fg: Rgba<u8>) -> Rgba<u8> {
    let a = fg.0[3] as u32;
    if a == 255 || bg.0[3] == 0 {
        return fg;
    }
    let inv = 255 - a;
    let out_a = a + (bg.0[3] as u32 * inv) / 255;
    if out_a == 0 {
        return Rgba([0, 0, 0, 0]);
    }
    let r = (fg.0[0] as u32 * a + bg.0[0] as u32 * inv) / 255;
    let g = (fg.0[1] as u32 * a + bg.0[1] as u32 * inv) / 255;
    let b = (fg.0[2] as u32 * a + bg.0[2] as u32 * inv) / 255;
    Rgba([r as u8, g as u8, b as u8, out_a.min(255) as u8])
}

#[derive(Debug, Clone, Copy)]
enum TexId {
    Skin,
    Cape,
}

#[derive(Debug, Clone, Copy)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    fn normalize(self) -> Self {
        let len = (self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        if len > 1e-6 {
            Self::new(self.x / len, self.y / len, self.z / len)
        } else {
            Self::new(0.0, 0.0, 1.0)
        }
    }

    fn rotate_x(self, rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(self.x, self.y * c - self.z * s, self.y * s + self.z * c)
    }

    fn rotate_y(self, rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(self.x * c + self.z * s, self.y, -self.x * s + self.z * c)
    }

    fn rotate_z(self, rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c, self.z)
    }
}

#[derive(Debug, Clone, Copy)]
struct Triangle {
    v: [Vec3; 3],
    /// Normalized UVs in `0.0..=1.0` range relative to canonical `64x64` (skin) or `64x32` (cape).
    uv: [(f32, f32); 3],
    tex_id: TexId,
    /// When true, base layer pixels with alpha < 255 are treated as opaque (standard Minecraft base skin rule).
    force_opaque: bool,
}

struct BoxSpec {
    center: Vec3,
    size: Vec3,
    tx: f32,
    ty: f32,
    uv_size: (f32, f32, f32),
    mirror_x: bool,
    rot: Vec3,
    pivot: Vec3,
    tex_id: TexId,
}

fn push_skin_box(out: &mut Vec<Triangle>, spec: BoxSpec) {
    let hx = spec.size.x * 0.5;
    let hy = spec.size.y * 0.5;
    let hz = spec.size.z * 0.5;

    let transform = |local: Vec3| -> Vec3 {
        let world = spec.center.add(local);
        if spec.rot.x == 0.0 && spec.rot.y == 0.0 && spec.rot.z == 0.0 {
            return world;
        }
        world
            .sub(spec.pivot)
            .rotate_x(spec.rot.x)
            .rotate_y(spec.rot.y)
            .rotate_z(spec.rot.z)
            .add(spec.pivot)
    };

    // 8 corners
    let p000 = transform(Vec3::new(-hx, -hy, -hz));
    let p100 = transform(Vec3::new(hx, -hy, -hz));
    let p010 = transform(Vec3::new(-hx, hy, -hz));
    let p110 = transform(Vec3::new(hx, hy, -hz));
    let p001 = transform(Vec3::new(-hx, -hy, hz));
    let p101 = transform(Vec3::new(hx, -hy, hz));
    let p011 = transform(Vec3::new(-hx, hy, hz));
    let p111 = transform(Vec3::new(hx, hy, hz));

    let (dx, dy, dz) = spec.uv_size;
    let tx = spec.tx;
    let ty = spec.ty;

    let uv_rect = |u0: f32, v0: f32, uw: f32, vh: f32, flip_u: bool| -> [(f32, f32); 4] {
        let a = u0 / 64.0;
        let b = (u0 + uw) / 64.0;
        let c = v0 / 64.0;
        let d = (v0 + vh) / 64.0;
        if flip_u {
            [(b, c), (a, c), (a, d), (b, d)]
        } else {
            [(a, c), (b, c), (b, d), (a, d)]
        }
    };

    let m = spec.mirror_x;
    let force_opaque = true;

    // Front (+Z): top-left p011, top-right p111, bot-right p101, bot-left p001
    push_quad(
        out,
        [p011, p111, p101, p001],
        uv_rect(tx + dz, ty + dz, dx, dy, m),
        spec.tex_id,
        force_opaque,
    );
    // Back (-Z): facing -Z, top-left is p110, top-right is p010, bot-right is p000, bot-left is p100
    push_quad(
        out,
        [p110, p010, p000, p100],
        uv_rect(tx + dz + dx + dz, ty + dz, dx, dy, m),
        spec.tex_id,
        force_opaque,
    );
    // Right (-X, player's right): top-left p010, top-right p011, bot-right p001, bot-left p000
    let (r_u, l_u) = if m {
        (tx + dz + dx, tx)
    } else {
        (tx, tx + dz + dx)
    };
    push_quad(
        out,
        [p010, p011, p001, p000],
        uv_rect(r_u, ty + dz, dz, dy, m),
        spec.tex_id,
        force_opaque,
    );
    // Left (+X, player's left): top-left p111, top-right p110, bot-right p100, bot-left p101
    push_quad(
        out,
        [p111, p110, p100, p101],
        uv_rect(l_u, ty + dz, dz, dy, m),
        spec.tex_id,
        force_opaque,
    );
    // Top (+Y): top-left p010 (back-right), top-right p110 (back-left), bot-right p111 (front-left), bot-left p011 (front-right)
    push_quad(
        out,
        [p010, p110, p111, p011],
        uv_rect(tx + dz, ty, dx, dz, m),
        spec.tex_id,
        force_opaque,
    );
    // Bottom (-Y): top-left p001, top-right p101, bot-right p100, bot-left p000
    push_quad(
        out,
        [p001, p101, p100, p000],
        uv_rect(tx + dz + dx, ty, dx, dz, m),
        spec.tex_id,
        force_opaque,
    );
}

fn push_cape_box(out: &mut Vec<Triangle>) {
    // Cape: 10x16x1 attached at upper back (y = 5.8, z = -2.05), hanging downward & tilted cleanly backward (-Z).
    // With Vec3::rotate_x(+rad), points below the pivot (y < 0) move toward -Z (behind the player).
    let pivot = Vec3::new(0.0, 5.8, -2.05);
    let center = Vec3::new(0.0, 5.8 - 8.0, -2.55);
    let hx = 5.0;
    let hy = 8.0;
    let hz = 0.5;
    let tilt_x = 0.16;

    let transform =
        |local: Vec3| -> Vec3 { center.add(local).sub(pivot).rotate_x(tilt_x).add(pivot) };

    let p000 = transform(Vec3::new(-hx, -hy, -hz));
    let p100 = transform(Vec3::new(hx, -hy, -hz));
    let p010 = transform(Vec3::new(-hx, hy, -hz));
    let p110 = transform(Vec3::new(hx, hy, -hz));
    let p001 = transform(Vec3::new(-hx, -hy, hz));
    let p101 = transform(Vec3::new(hx, -hy, hz));
    let p011 = transform(Vec3::new(-hx, hy, hz));
    let p111 = transform(Vec3::new(hx, hy, hz));

    let uv = |u0: f32, v0: f32, uw: f32, vh: f32| -> [(f32, f32); 4] {
        [
            (u0 / 64.0, v0 / 32.0),
            ((u0 + uw) / 64.0, v0 / 32.0),
            ((u0 + uw) / 64.0, (v0 + vh) / 32.0),
            (u0 / 64.0, (v0 + vh) / 32.0),
        ]
    };

    // Outer back face of cape (-Z, visible from behind) maps to Minecraft cape front (1, 1, 10x16)
    push_quad(
        out,
        [p110, p010, p000, p100],
        uv(1.0, 1.0, 10.0, 16.0),
        TexId::Cape,
        true,
    );
    // Inner face (+Z, facing player's back) maps to (12, 1, 10x16)
    push_quad(
        out,
        [p011, p111, p101, p001],
        uv(12.0, 1.0, 10.0, 16.0),
        TexId::Cape,
        true,
    );
    // Right edge (-X, viewer's right when looking from behind)
    push_quad(
        out,
        [p010, p011, p001, p000],
        uv(11.0, 1.0, 1.0, 16.0),
        TexId::Cape,
        true,
    );
    // Left edge (+X, viewer's left when looking from behind)
    push_quad(
        out,
        [p111, p110, p100, p101],
        uv(0.0, 1.0, 1.0, 16.0),
        TexId::Cape,
        true,
    );
    // Top (+Y) & Bottom (-Y)
    push_quad(
        out,
        [p010, p110, p111, p011],
        uv(1.0, 0.0, 10.0, 1.0),
        TexId::Cape,
        true,
    );
    push_quad(
        out,
        [p001, p101, p100, p000],
        uv(11.0, 0.0, 10.0, 1.0),
        TexId::Cape,
        true,
    );
}

fn cape_region_has_pixels(cape: &RgbaImage, u0: u32, u1: u32, v0: u32, v1: u32) -> bool {
    let w = cape.width();
    let h = cape.height();
    if w < 64 || h < 32 {
        return false;
    }
    let x0 = (u0 * w) / 64;
    let x1 = (u1 * w) / 64;
    let y0 = (v0 * h) / 32;
    let y1 = (v1 * h) / 32;
    for y in y0..y1.min(h) {
        for x in x0..x1.min(w) {
            if cape.get_pixel(x, y).0[3] >= 128 {
                return true;
            }
        }
    }
    false
}

/// Returns true if a cape texture (64x32 or HD multiple) contains painted Elytra pixels
/// in the official Minecraft Elytra UV region `(22..46, 0..22)` (checking both outer `(36..46, 2..22)`
/// and inner `(24..34, 2..22)` wing faces).
fn cape_has_elytra_pixels(cape: &RgbaImage) -> bool {
    cape_region_has_pixels(cape, 24, 34, 2, 22) || cape_region_has_pixels(cape, 36, 46, 2, 22)
}

/// Official Minecraft Elytra wing pixel mask (10 wide x 20 tall) in `(24..34, 2..22)`:
/// Col 0 (`u=24`) is the curved inner/spine edge; Col 9 (`u=33`) is the straight outer wing edge.
/// On the outer back face `(36..46, 2..22)`, this mask is mirrored horizontally so `u=36` is the
/// straight outer edge and `u=45` is the curved inner edge.
const ELYTRA_WING_MASK: [&str; 20] = [
    "..######..",
    ".########.",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    "##########",
    ".#########",
    "..########",
    "..########",
    "...#######",
    "....######",
    ".....#####",
    "......###.",
];

/// Generates an authentic 64x32 default Minecraft Elytra texture (vanilla pale-silver wing silhouette
/// with darker border and transparent corners at UV offset (22, 0), size 10x20x2).
fn default_elytra_texture() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(64, 32, image::Rgba([0, 0, 0, 0]));
    let fill_wing_face = |img: &mut RgbaImage, ox: u32, oy: u32, flip_x: bool| {
        for (row, line) in ELYTRA_WING_MASK.iter().enumerate() {
            for (col, ch) in line.chars().take(10).enumerate() {
                if ch != '#' {
                    continue;
                }
                let is_edge = row == 0
                    || row == 19
                    || col == 0
                    || col == 9
                    || line.as_bytes().get(col.wrapping_sub(1)) != Some(&b'#')
                    || line.as_bytes().get(col + 1) != Some(&b'#');
                let px = if is_edge {
                    image::Rgba([106, 106, 120, 255])
                } else if (row + col) % 6 == 0 {
                    image::Rgba([148, 148, 162, 255])
                } else {
                    image::Rgba([168, 168, 182, 255])
                };
                let dst_x = if flip_x {
                    ox + (9 - col as u32)
                } else {
                    ox + col as u32
                };
                img.put_pixel(dst_x, oy + row as u32, px);
            }
        }
    };
    fill_wing_face(&mut img, 24, 2, false);
    fill_wing_face(&mut img, 36, 2, true);
    let edge_col = image::Rgba([108, 108, 122, 255]);
    for (row, line) in ELYTRA_WING_MASK.iter().enumerate() {
        let bytes = line.as_bytes();
        if bytes.first() == Some(&b'#') {
            img.put_pixel(22, 2 + row as u32, edge_col);
            img.put_pixel(23, 2 + row as u32, edge_col);
        }
        if bytes.get(9) == Some(&b'#') {
            img.put_pixel(34, 2 + row as u32, edge_col);
            img.put_pixel(35, 2 + row as u32, edge_col);
        }
    }
    for x in 26..32 {
        img.put_pixel(x, 0, edge_col);
        img.put_pixel(x, 1, edge_col);
    }
    img
}

/// Pushes left and right Elytra wings matching Minecraft's official `ElytraModel.java` & `ElytraLayer.java`:
/// - `ElytraLayer`: translates `(0, 0, 0.125)` blocks = `(0, 0, -2.0)` in CrabMC's +Z-forward space.
/// - `ElytraModel.createLayer()`:
///   - `left_wing`: `texOffs(22, 0)`, `addBox(-10, 0, 0, 10, 20, 2, CubeDeformation(1.0F))`,
///     `PartPose.offsetAndRotation(5, 0, 0, 0.2617994F, 0, -0.2617994F)`
///   - `right_wing`: `texOffs(22, 0).mirror()`, `addBox(0, 0, 0, 10, 20, 2, CubeDeformation(1.0F))`,
///     `PartPose.offsetAndRotation(-5, 0, 0, 0.2617994F, 0, 0.2617994F)`
/// - Converted to CrabMC coordinates (`x_c = x_mc`, `y_c = 6.0 - y_mc`, `z_c = -z_mc`):
///   - `CubeDeformation(1.0F)` inflates the physical cuboid by 1px on every axis (`12x22x4`) while
///     preserving the `10x20x2` UV layout at `(22, 0)` on the `64x32` cape/elytra texture sheet.
///   - Resting standing pose: `rot_x = +15°` (tilts backward), `rot_z = +15°` (left) / `-15°` (right).
fn push_elytra_wings(out: &mut Vec<Triangle>, cape_tex: Option<&RgbaImage>) {
    const X_ROT: f32 = 0.261_799_4; // +15 deg (PI / 12)
    const Z_FAN: f32 = 0.261_799_4; // ±15 deg (PI / 12)
    const INFLATE: f32 = 1.0; // CubeDeformation(1.0F)

    // Inspect which Elytra UV sub-regions are actually painted on the active cape texture.
    // Official Mojang cape PNGs and vanilla `elytra.png` paint `(24..34, 2..22)` (Minecraft's
    // north face) and leave `(36..46, 2..22)` (south face) completely transparent because
    // Minecraft's `ElytraLayer` renders with `RenderType.armorCutoutNoCull`. Mirroring the
    // painted face onto the unpainted opposite face (and falling back on unpainted side/bottom
    // strips) ensures every viewing angle (rear, front, sides, top, bottom) renders solidly
    // while keeping backface culling enabled.
    let has_inner_face = cape_tex.is_none_or(|c| cape_region_has_pixels(c, 24, 34, 2, 22));
    let has_outer_face = cape_tex.is_none_or(|c| cape_region_has_pixels(c, 36, 46, 2, 22));
    let has_left_strip = cape_tex.is_none_or(|c| cape_region_has_pixels(c, 22, 24, 2, 22));
    let has_right_strip = cape_tex.is_none_or(|c| cape_region_has_pixels(c, 34, 36, 2, 22));
    let has_top_strip = cape_tex.is_none_or(|c| cape_region_has_pixels(c, 24, 34, 0, 2));
    let has_bottom_strip = cape_tex.is_none_or(|c| cape_region_has_pixels(c, 34, 44, 0, 2));

    let uv_rect = |u0: f32, v0: f32, uw: f32, vh: f32, flip_u: bool| -> [(f32, f32); 4] {
        let a = u0 / 64.0;
        let b = (u0 + uw) / 64.0;
        let c = v0 / 32.0;
        let d = (v0 + vh) / 32.0;
        if flip_u {
            [(b, c), (a, c), (a, d), (b, d)]
        } else {
            [(a, c), (b, c), (b, d), (a, d)]
        }
    };

    for is_right in [false, true] {
        let sign = if is_right { -1.0_f32 } else { 1.0_f32 };
        // Tiny 0.02px Z separation avoids Z-fighting where the two wings overlap near the spine.
        let pivot = Vec3::new(5.0 * sign, 6.0, if is_right { -2.02 } else { -2.0 });
        let (x_min, x_max) = if is_right {
            (0.0 - INFLATE, 10.0 + INFLATE)
        } else {
            (-10.0 - INFLATE, 0.0 + INFLATE)
        };
        let (y_min, y_max) = (-20.0 - INFLATE, 0.0 + INFLATE);
        let (z_min, z_max) = (-2.0 - INFLATE, 0.0 + INFLATE);

        let rot_z = Z_FAN * sign;
        let transform = |local: Vec3| -> Vec3 { local.rotate_x(X_ROT).rotate_z(rot_z).add(pivot) };

        let p000 = transform(Vec3::new(x_min, y_min, z_min));
        let p100 = transform(Vec3::new(x_max, y_min, z_min));
        let p010 = transform(Vec3::new(x_min, y_max, z_min));
        let p110 = transform(Vec3::new(x_max, y_max, z_min));
        let p001 = transform(Vec3::new(x_min, y_min, z_max));
        let p101 = transform(Vec3::new(x_max, y_min, z_max));
        let p011 = transform(Vec3::new(x_min, y_max, z_max));
        let p111 = transform(Vec3::new(x_max, y_max, z_max));

        // Minecraft ModelPart.Cube UV unwrapping for texOffs(22, 0), size (10, 20, 2):
        // - left_wing:  mirror = false (is_right == false)
        // - right_wing: mirror = true  (is_right == true)
        let m = is_right;

        // Front (+Z, inner face facing player's back) -> (24, 2, 10x20), fallback to mirrored (36, 2)
        let front_uv = if has_inner_face {
            uv_rect(24.0, 2.0, 10.0, 20.0, m)
        } else {
            uv_rect(36.0, 2.0, 10.0, 20.0, !m)
        };
        push_quad(out, [p011, p111, p101, p001], front_uv, TexId::Cape, false);

        // Back (-Z, outer visible face from behind) -> (36, 2, 10x20) when painted,
        // otherwise mirrored (24, 2, 10x20) so official Mojang capes render cleanly from the rear.
        let back_uv = if has_outer_face {
            uv_rect(36.0, 2.0, 10.0, 20.0, m)
        } else {
            uv_rect(24.0, 2.0, 10.0, 20.0, !m)
        };
        push_quad(out, [p110, p010, p000, p100], back_uv, TexId::Cape, false);

        // Right (-X) & Left (+X) thickness strips -> (22, 2) and (34, 2), size 2x20 (swapped when mirrored).
        // Fall back to the painted strip or adjacent wing-edge column if a strip is transparent.
        let resolve_strip =
            |primary_u: f32, primary_ok: bool, alt_u: f32, alt_ok: bool, edge_u: f32| {
                if primary_ok {
                    uv_rect(primary_u, 2.0, 2.0, 20.0, m)
                } else if alt_ok {
                    uv_rect(alt_u, 2.0, 2.0, 20.0, m)
                } else {
                    uv_rect(edge_u, 2.0, 1.0, 20.0, false)
                }
            };
        let (r_uv, l_uv) = if m {
            (
                resolve_strip(34.0, has_right_strip, 22.0, has_left_strip, 33.0),
                resolve_strip(22.0, has_left_strip, 34.0, has_right_strip, 24.0),
            )
        } else {
            (
                resolve_strip(22.0, has_left_strip, 34.0, has_right_strip, 24.0),
                resolve_strip(34.0, has_right_strip, 22.0, has_left_strip, 33.0),
            )
        };
        push_quad(out, [p010, p011, p001, p000], r_uv, TexId::Cape, false);
        push_quad(out, [p111, p110, p100, p101], l_uv, TexId::Cape, false);

        // Top (+Y) -> (24, 0, 10x2), fallback to top edge of painted wing face
        let top_uv = if has_top_strip {
            uv_rect(24.0, 0.0, 10.0, 2.0, m)
        } else if has_inner_face {
            uv_rect(24.0, 2.0, 10.0, 2.0, m)
        } else {
            uv_rect(36.0, 2.0, 10.0, 2.0, !m)
        };
        push_quad(out, [p010, p110, p111, p011], top_uv, TexId::Cape, false);

        // Bottom (-Y) -> (34, 0, 10x2), fallback to top strip if unpainted
        let bottom_uv = if has_bottom_strip {
            uv_rect(34.0, 0.0, 10.0, 2.0, m)
        } else {
            top_uv
        };
        push_quad(out, [p001, p101, p100, p000], bottom_uv, TexId::Cape, false);
    }
}

fn push_quad(
    out: &mut Vec<Triangle>,
    corners: [Vec3; 4],
    uvs: [(f32, f32); 4],
    tex_id: TexId,
    force_opaque: bool,
) {
    // Winding order for outward-facing CCW in screen space (y down -> CW in screen space)
    out.push(Triangle {
        v: [corners[0], corners[1], corners[2]],
        uv: [uvs[0], uvs[1], uvs[2]],
        tex_id,
        force_opaque,
    });
    out.push(Triangle {
        v: [corners[0], corners[2], corners[3]],
        uv: [uvs[0], uvs[2], uvs[3]],
        tex_id,
        force_opaque,
    });
}

#[allow(clippy::too_many_arguments)]
fn rasterize_triangle(
    tri: &Triangle,
    project: &impl Fn(Vec3) -> (Vec3, Vec3),
    light_dir: Vec3,
    skin: &RgbaImage,
    cape: Option<&RgbaImage>,
    w: usize,
    h: usize,
    color_buf: &mut [u8],
    depth_buf: &mut [f32],
    cull_backfaces: bool,
    is_overlay: bool,
) {
    let (s0, r0) = project(tri.v[0]);
    let (s1, r1) = project(tri.v[1]);
    let (s2, r2) = project(tri.v[2]);

    if s0.z <= 0.5 || s1.z <= 0.5 || s2.z <= 0.5 {
        return;
    }

    // Screen-space signed area (screen Y goes down, so front-facing CW triangles have area < 0)
    let area = edge_fn(s0.x, s0.y, s1.x, s1.y, s2.x, s2.y);
    if area.abs() < 1e-4 {
        return;
    }
    if cull_backfaces && area > 0.0 {
        return;
    }

    // View-space face normal for subtle directional shading
    let normal = r1.sub(r0).cross(r2.sub(r0)).normalize();
    let ndl = normal.dot(light_dir).abs();
    let shade = 0.78 + 0.22 * ndl;

    let min_x = s0.x.min(s1.x).min(s2.x).floor().max(0.0) as usize;
    let max_x = s0.x.max(s1.x).max(s2.x).ceil().min((w - 1) as f32) as usize;
    let min_y = s0.y.min(s1.y).min(s2.y).floor().max(0.0) as usize;
    let max_y = s0.y.max(s1.y).max(s2.y).ceil().min((h - 1) as f32) as usize;

    if min_x > max_x || min_y > max_y {
        return;
    }

    let inv_area = 1.0 / area;
    let inv_z0 = 1.0 / s0.z;
    let inv_z1 = 1.0 / s1.z;
    let inv_z2 = 1.0 / s2.z;

    let u0_z = tri.uv[0].0 * inv_z0;
    let v0_z = tri.uv[0].1 * inv_z0;
    let u1_z = tri.uv[1].0 * inv_z1;
    let v1_z = tri.uv[1].1 * inv_z1;
    let u2_z = tri.uv[2].0 * inv_z2;
    let v2_z = tri.uv[2].1 * inv_z2;

    let tex = match tri.tex_id {
        TexId::Skin => skin,
        TexId::Cape => match cape {
            Some(c) => c,
            None => return,
        },
    };
    let tex_w = tex.width() as f32;
    let tex_h = tex.height() as f32;
    // Legacy 64x32 skin UVs are specified on 64x64 normalized coords; scale V by 2 for 64x32
    let v_scale = match tri.tex_id {
        TexId::Skin if tex.height() == 32 => 2.0,
        _ => 1.0,
    };

    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        let row_off = py * w;
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let w0 = edge_fn(s1.x, s1.y, s2.x, s2.y, fx, fy) * inv_area;
            let w1 = edge_fn(s2.x, s2.y, s0.x, s0.y, fx, fy) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }

            let inv_z = w0 * inv_z0 + w1 * inv_z1 + w2 * inv_z2;
            let z = 1.0 / inv_z;
            let idx = row_off + px;
            if z >= depth_buf[idx] {
                continue;
            }

            let u = ((w0 * u0_z + w1 * u1_z + w2 * u2_z) * z).clamp(0.0, 0.99999);
            let v = (((w0 * v0_z + w1 * v1_z + w2 * v2_z) * z) * v_scale).clamp(0.0, 0.99999);

            // Nearest-neighbor sampling to preserve crisp Minecraft pixel art
            let tx = (u * tex_w).floor() as u32;
            let ty = (v * tex_h).floor() as u32;
            let raw = tex.get_pixel(tx.min(tex.width() - 1), ty.min(tex.height() - 1));
            let alpha = if !is_overlay && tri.force_opaque {
                255
            } else {
                raw.0[3]
            };
            if alpha == 0 {
                continue;
            }

            let r = ((raw.0[0] as f32 * shade).min(255.0)) as u8;
            let g = ((raw.0[1] as f32 * shade).min(255.0)) as u8;
            let b = ((raw.0[2] as f32 * shade).min(255.0)) as u8;

            let pix_off = idx * 4;
            if alpha == 255 {
                depth_buf[idx] = z;
                color_buf[pix_off] = r;
                color_buf[pix_off + 1] = g;
                color_buf[pix_off + 2] = b;
                color_buf[pix_off + 3] = 255;
            } else {
                let bg = Rgba([
                    color_buf[pix_off],
                    color_buf[pix_off + 1],
                    color_buf[pix_off + 2],
                    color_buf[pix_off + 3],
                ]);
                let blended = blend_rgba(bg, Rgba([r, g, b, alpha]));
                color_buf[pix_off] = blended.0[0];
                color_buf[pix_off + 1] = blended.0[1];
                color_buf[pix_off + 2] = blended.0[2];
                color_buf[pix_off + 3] = blended.0[3];
            }
        }
    }
}

#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cape_has_elytra_pixels_checks_official_elytra_regions_only() {
        let mut cape_only = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
        // Paint cape front (1..11, 1..17) bright red, leaving Elytra region empty
        for y in 1..17 {
            for x in 1..11 {
                cape_only.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }
        assert!(!cape_has_elytra_pixels(&cape_only));

        // Paint outer Elytra face (36..46, 2..22) bright green
        let mut with_outer = cape_only.clone();
        with_outer.put_pixel(40, 10, Rgba([0, 255, 0, 255]));
        assert!(cape_has_elytra_pixels(&with_outer));

        // Paint inner Elytra face (24..34, 2..22) bright blue
        let mut with_inner = cape_only;
        with_inner.put_pixel(28, 10, Rgba([0, 0, 255, 255]));
        assert!(cape_has_elytra_pixels(&with_inner));
    }

    #[test]
    fn elytra_renders_dedicated_cape_region_and_never_duplicates_cape_front() {
        let skin = placeholder_mannequin_skin();
        let back_cam = PreviewCamera {
            yaw_deg: 180.0,
            pitch_deg: 0.0,
            zoom: 1.0,
        };

        // Case 1: Cape PNG with red cape front (1..11, 1..17) and green Elytra outer face (36..46, 2..22)
        let mut dual_cape = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
        for y in 1..17 {
            for x in 1..11 {
                dual_cape.put_pixel(x, y, Rgba([240, 20, 20, 255]));
            }
        }
        for y in 2..22 {
            for x in 36..46 {
                dual_cape.put_pixel(x, y, Rgba([20, 240, 40, 255]));
            }
        }
        let frame_with_elytra = SkinPreviewRenderer::render(
            120,
            150,
            &skin,
            SkinVariant::Classic,
            Some(&dual_cape),
            true,
            back_cam,
        );
        let mut green_pixels = 0usize;
        let mut red_pixels = 0usize;
        for chunk in frame_with_elytra.rgba.as_chunks::<4>().0 {
            if chunk[3] > 200 {
                if chunk[1] > 150 && chunk[0] < 80 {
                    green_pixels += 1;
                }
                if chunk[0] > 150 && chunk[1] < 80 {
                    red_pixels += 1;
                }
            }
        }
        assert!(
            green_pixels > 100,
            "expected green Elytra outer face pixels, got {green_pixels}"
        );
        assert_eq!(
            red_pixels, 0,
            "cape front pixels must never leak onto Elytra wings"
        );

        // Case 2: Cape-only PNG (red front, empty Elytra region) must fall back to default gray Elytra
        let mut cape_only = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
        for y in 1..17 {
            for x in 1..11 {
                cape_only.put_pixel(x, y, Rgba([240, 20, 20, 255]));
            }
        }
        let frame_fallback = SkinPreviewRenderer::render(
            120,
            150,
            &skin,
            SkinVariant::Classic,
            Some(&cape_only),
            true,
            back_cam,
        );
        let red_fallback = frame_fallback
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|c| c[3] > 128 && c[0] > 150 && c[1] < 80)
            .count();
        assert_eq!(
            red_fallback, 0,
            "cape-only texture must fall back to default Elytra instead of duplicating cape front"
        );
    }

    #[test]
    fn single_sided_mojang_cape_elytra_renders_from_rear_sides_and_front() {
        let skin = RgbaImage::from_pixel(64, 64, Rgba([120, 120, 120, 255]));
        // Official Mojang cape style: ONLY (24..34, 2..22) painted bright magenta; (36..46, 2..22) transparent.
        let mut mojang_cape = RgbaImage::from_pixel(64, 32, Rgba([0, 0, 0, 0]));
        for y in 2..22 {
            for x in 24..34 {
                mojang_cape.put_pixel(x, y, Rgba([230, 30, 220, 255]));
            }
        }

        for (label, yaw) in [("rear", 180.0), ("left", 90.0), ("right", -90.0)] {
            let cam = PreviewCamera {
                yaw_deg: yaw,
                pitch_deg: 8.0,
                zoom: 1.0,
            };
            let frame = SkinPreviewRenderer::render(
                120,
                150,
                &skin,
                SkinVariant::Classic,
                Some(&mojang_cape),
                true,
                cam,
            );
            let magenta_pixels = frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|c| c[3] > 200 && c[0] > 140 && c[1] < 80 && c[2] > 130)
                .count();
            assert!(
                magenta_pixels > 20,
                "expected visible Elytra pixels from {label} view (yaw={yaw}), got {magenta_pixels}"
            );
        }
    }
}
