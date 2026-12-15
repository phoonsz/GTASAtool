//! Camera and view matrices.
use super::*;

// ---------------------------------------------------------------------------------------------- view
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Radians around the up axis (GTA is Z up).
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    /// Multiples of the model radius.
    pub distance: f32,
    /// In model radii, screen space.
    pub pan_x: f32,
    pub pan_y: f32,
    pub wireframe: bool,
    pub cull_back: bool,
    pub textures: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { yaw: 0.6, pitch: 0.35, distance: 3.0, pan_x: 0.0, pan_y: 0.0, wireframe: false, cull_back: false, textures: true }
    }
}

/// Which parts are drawn by default: normal parts that do not lie on top of another part.
pub fn default_visible_parts(model: &Model) -> Vec<u8> {
    model.parts.iter().map(|p| u8::from(p.role == Role::Normal && !p.duplicate)).collect()
}

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub camera: Camera,
    /// One flag per part; empty = default_visible_parts.
    pub part_visible: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Background, top and bottom row of a vertical gradient (the GUI takes it from its theme).
    pub background: [[u8; 3]; 2],
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions { camera: Camera::default(), part_visible: Vec::new(), width: 512, height: 512, background: [[34, 34, 40], [56, 56, 62]] }
    }
}

/// Textures by lower case name. Missing entries draw in the material colour.
pub type TextureSet = BTreeMap<String, ImageRGBA>;

/// 4x4 matrices, row-major, used by both renderers so that the two views agree.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// model -> view
    pub world: Matrix,
    /// view -> clip
    pub projection: Matrix,
    pub view_pos: [f32; 3],
}

pub fn make_view(model: &Model, cam: &Camera, aspect: f32) -> View {
    let c = model.centre();
    let radius = model.radius();
    let dist = cam.distance.max(0.2) * radius;
    let (sy, cy) = cam.yaw.sin_cos();
    let (sp, cp) = cam.pitch.sin_cos();
    // Eye on a sphere around the centre, Z up.
    let eye = [c[0] + dist * cp * cy, c[1] + dist * cp * sy, c[2] + dist * sp];
    let mut f = [c[0] - eye[0], c[1] - eye[1], c[2] - eye[2]];
    let fl = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
    f.iter_mut().for_each(|x| *x /= fl);
    let mut right = [f[1], -f[0], 0.0f32]; // f x up(0,0,1)
    let rl = (right[0] * right[0] + right[1] * right[1]).sqrt();
    if rl > 1e-6 {
        right[0] /= rl;
        right[1] /= rl;
    } else {
        right[0] = 1.0;
        right[1] = 0.0;
    }
    let up = [right[1] * f[2] - right[2] * f[1], right[2] * f[0] - right[0] * f[2], right[0] * f[1] - right[1] * f[0]];
    // View matrix (row vectors), with pan applied in view space.
    let tx = -(eye[0] * right[0] + eye[1] * right[1] + eye[2] * right[2]) + cam.pan_x * radius;
    let ty = -(eye[0] * up[0] + eye[1] * up[1] + eye[2] * up[2]) + cam.pan_y * radius;
    let tz = -(eye[0] * f[0] + eye[1] * f[1] + eye[2] * f[2]);
    let world = [right[0], up[0], f[0], 0., right[1], up[1], f[1], 0., right[2], up[2], f[2], 0., tx, ty, tz, 1.];
    let t = 1.0 / (0.9f32 * 0.5).tan();
    let (zn, zf) = ((dist * 0.01).max(1e-3), dist + radius * 4.0);
    let projection =
        [t / aspect, 0., 0., 0., 0., t, 0., 0., 0., 0., zf / (zf - zn), 1., 0., 0., -zn * zf / (zf - zn), 0.];
    View { world, projection, view_pos: eye }
}
