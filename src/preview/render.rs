//! CPU rendering of the preview's 3D body.
//!
//! The online dialog draws its OBJ with a WebGL engine; the app has no WebGL
//! context, so this module projects the same triangles itself. The camera is an
//! orbit around the model's bounding-box centre with a perspective lens, the
//! shading is one directional light with an ambient term and a Blinn-Phong
//! highlight, and the ground plane gives the view the same horizon the online
//! dialog has. Final-quality frames are rendered at twice the panel size and
//! box-filtered down, which is also what gives the edges their anti-aliasing.

use crate::preview::obj::Mesh;
use gpui_kit::RenderImage;
use image::{Frame, ImageBuffer, Rgba, RgbaImage};

const FOV_DEGREES: f32 = 35.0;
const NEAR_PLANE: f32 = 0.05;
const LIGHT_DIRECTION: [f32; 3] = [0.35, -0.55, 0.75];
const AMBIENT: f32 = 0.30;
const DIFFUSE: f32 = 0.80;
const SPECULAR: f32 = 0.35;
const SHININESS: f32 = 32.0;

/// Where the 3D view is looking from, and how far it is zoomed in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    /// Rotation around the model's Z axis, in degrees; 0 looks from the front.
    pub yaw: f32,
    /// Elevation above the horizon, in degrees.
    pub pitch: f32,
    /// The fit computed at load time is 1.0.
    pub zoom: f32,
    /// Right-drag pan, in panel pixels.
    pub pan: [f32; 2],
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            // Front-on and slightly above, matching the angle the online
            // 3D panel opens with.
            yaw: 0.0,
            pitch: 15.0,
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }
}

impl OrbitCamera {
    pub fn fitted() -> Self {
        Self::default()
    }
}

/// Whether a frame is for interaction or for the final, sharp view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Draft,
    Final,
}

/// The camera a model should start at.
pub fn default_camera(_mesh: &Mesh) -> OrbitCamera {
    OrbitCamera::fitted()
}

/// Renders the model into an RGBA image of `panel_px` square.
pub fn render_model(
    mesh: &Mesh,
    camera: &OrbitCamera,
    panel_px: u32,
    quality: Quality,
) -> Option<RgbaImage> {
    let panel_px = panel_px.max(16);
    let supersample = if quality == Quality::Final { 2 } else { 1 };
    let size = panel_px.saturating_mul(supersample);
    let cull_backfaces = quality == Quality::Draft;
    let pixels = render_raw(mesh, camera, size, cull_backfaces)?;
    let image = RgbaImage::from_raw(size, size, pixels)?;
    if supersample == 1 {
        Some(image)
    } else {
        Some(downsample(&image, panel_px))
    }
}

/// Copies an RGBA frame into the premultiplied BGRA buffer GPUI paints.
pub fn to_render_image(image: RgbaImage) -> RenderImage {
    let (width, height) = image.dimensions();
    let mut bytes = image.into_raw();
    for pixel in bytes.chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        let red = pixel[0] as u32 * alpha / 255;
        let green = pixel[1] as u32 * alpha / 255;
        let blue = pixel[2] as u32 * alpha / 255;
        pixel[0] = blue as u8;
        pixel[1] = green as u8;
        pixel[2] = red as u8;
    }

    let buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width, height, bytes)
        .expect("the pixel buffer keeps the image dimensions");
    RenderImage::new([Frame::new(buffer)])
}

fn downsample(image: &RgbaImage, size: u32) -> RgbaImage {
    let mut output = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let mut sums = [0u32; 4];
            for dy in 0..2 {
                for dx in 0..2 {
                    let pixel = image.get_pixel(x * 2 + dx, y * 2 + dy);
                    for channel in 0..4 {
                        sums[channel] += pixel[channel] as u32;
                    }
                }
            }
            output.put_pixel(
                x,
                y,
                Rgba([
                    (sums[0] / 4) as u8,
                    (sums[1] / 4) as u8,
                    (sums[2] / 4) as u8,
                    (sums[3] / 4) as u8,
                ]),
            );
        }
    }
    output
}

fn render_raw(
    mesh: &Mesh,
    camera: &OrbitCamera,
    size: u32,
    cull_backfaces: bool,
) -> Option<Vec<u8>> {
    if mesh.faces.is_empty() {
        return None;
    }

    let view = View::new(mesh, camera, size as f32);
    let pixel_count = (size as usize) * (size as usize);
    let threads = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(8);

    if threads <= 1 || mesh.faces.len() < 4096 {
        let mut pixels = gradient_background(size);
        let mut depth = vec![0f32; pixel_count];
        render_faces(
            &view,
            mesh,
            0..mesh.faces.len(),
            &mut pixels,
            &mut depth,
            cull_backfaces,
        );
        if cull_backfaces && depth.iter().all(|value| *value == 0.0) {
            return render_raw(mesh, camera, size, false);
        }
        return Some(pixels);
    }

    let chunk = mesh.faces.len().div_ceil(threads);
    let view = &view;
    let rendered = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for thread_index in 0..threads {
            let start = thread_index * chunk;
            if start >= mesh.faces.len() {
                break;
            }
            let end = (start + chunk).min(mesh.faces.len());
            handles.push(scope.spawn(move || {
                let mut pixels = gradient_background(size);
                let mut depth = vec![0f32; pixel_count];
                render_faces(
                    &view,
                    mesh,
                    start..end,
                    &mut pixels,
                    &mut depth,
                    cull_backfaces,
                );
                (pixels, depth)
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().expect("preview raster thread"))
            .collect::<Vec<_>>()
    });

    let mut pixels = gradient_background(size);
    let mut depth = vec![0f32; pixel_count];
    for (thread_pixels, thread_depth) in rendered {
        for index in 0..pixel_count {
            if thread_depth[index] > depth[index] {
                depth[index] = thread_depth[index];
                let offset = index * 4;
                pixels[offset..offset + 4].copy_from_slice(&thread_pixels[offset..offset + 4]);
            }
        }
    }

    // If the model is wound the other way around, culling would leave an empty
    // frame; fall back to the two-sided pass instead of showing nothing.
    if cull_backfaces && depth.iter().all(|value| *value == 0.0) {
        return render_raw(mesh, camera, size, false);
    }
    Some(pixels)
}

fn render_faces(
    view: &View,
    mesh: &Mesh,
    faces: std::ops::Range<usize>,
    pixels: &mut [u8],
    depth: &mut [f32],
    cull_backfaces: bool,
) {
    for index in faces {
        let face = mesh.faces[index];
        let material = mesh
            .materials
            .get(mesh.face_material[index] as usize)
            .copied()
            .unwrap_or_default();
        if material.alpha < 0.5 {
            continue;
        }

        let p0 = mesh.positions[face[0] as usize];
        let p1 = mesh.positions[face[1] as usize];
        let p2 = mesh.positions[face[2] as usize];
        if cull_backfaces {
            let normal = cross(sub(p1, p0), sub(p2, p0));
            if dot(normal, sub(view.eye, p0)) <= 0.0 {
                continue;
            }
        }

        let Some(color) = view.shade_face(mesh, face, material) else {
            continue;
        };
        view.rasterize(pixels, depth, [p0, p1, p2], color);
    }
}

/// The panel's own background: a light sky fading into the darker ground the
/// online viewer paints behind the model, with a fixed horizon so the view has
/// the same two-tone backdrop from every angle.
fn gradient_background(size: u32) -> Vec<u8> {
    let size = size.max(1);
    let mut pixels = vec![0u8; (size as usize) * (size as usize) * 4];
    let horizon = (size as f32 * 0.57).round() as u32;
    let sky_top = [0xBFu8, 0xBF, 0xD9];
    let sky_horizon = [0xA8u8, 0xA8, 0xC2];
    let ground = [0x6Du8, 0x6D, 0x87];
    let ground_bottom = [0x74u8, 0x74, 0x8B];
    for y in 0..size {
        let color = if y < horizon {
            let t = y as f32 / horizon.max(1) as f32;
            [
                lerp_channel(sky_top[0], sky_horizon[0], t),
                lerp_channel(sky_top[1], sky_horizon[1], t),
                lerp_channel(sky_top[2], sky_horizon[2], t),
            ]
        } else {
            let t = (y - horizon) as f32 / (size - horizon).max(1) as f32;
            [
                lerp_channel(ground[0], ground_bottom[0], t),
                lerp_channel(ground[1], ground_bottom[1], t),
                lerp_channel(ground[2], ground_bottom[2], t),
            ]
        };
        let row = (y as usize) * (size as usize) * 4;
        for x in 0..size {
            let offset = row + (x as usize) * 4;
            pixels[offset] = color[0];
            pixels[offset + 1] = color[1];
            pixels[offset + 2] = color[2];
            pixels[offset + 3] = 255;
        }
    }
    pixels
}

fn lerp_channel(from: u8, to: u8, t: f32) -> u8 {
    (from as f32 + (to as f32 - from as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

struct View {
    size: f32,
    eye: [f32; 3],
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    focal: f32,
}

impl View {
    fn new(mesh: &Mesh, camera: &OrbitCamera, size: f32) -> Self {
        let pitch = camera.pitch.clamp(-85.0, 85.0).to_radians();
        let yaw = camera.yaw.to_radians();
        let eye_direction = [
            yaw.sin() * pitch.cos(),
            -yaw.cos() * pitch.cos(),
            pitch.sin(),
        ];
        let forward = [-eye_direction[0], -eye_direction[1], -eye_direction[2]];
        let right = normalize(cross(forward, [0.0, 0.0, 1.0])).unwrap_or([1.0, 0.0, 0.0]);
        let up = cross(right, forward);
        let focal = (size / 2.0) / (FOV_DEGREES.to_radians() / 2.0).tan();
        let center = mesh.bounds.center();

        let mut distance =
            fit_distance(mesh, center, eye_direction, forward, right, up, focal, size);
        distance /= camera.zoom.clamp(0.3, 6.0);

        let world_per_pixel = 2.0 * distance * (FOV_DEGREES.to_radians() / 2.0).tan() / size;
        let target = [
            center[0] - right[0] * camera.pan[0] * world_per_pixel
                + up[0] * camera.pan[1] * world_per_pixel,
            center[1] - right[1] * camera.pan[0] * world_per_pixel
                + up[1] * camera.pan[1] * world_per_pixel,
            center[2] - right[2] * camera.pan[0] * world_per_pixel
                + up[2] * camera.pan[1] * world_per_pixel,
        ];
        let eye = [
            target[0] + eye_direction[0] * distance,
            target[1] + eye_direction[1] * distance,
            target[2] + eye_direction[2] * distance,
        ];

        Self {
            size,
            eye,
            forward,
            right,
            up,
            focal,
        }
    }

    fn project(&self, point: [f32; 3]) -> Option<(f32, f32, f32)> {
        let relative = sub(point, self.eye);
        let depth = dot(relative, self.forward);
        if depth <= NEAR_PLANE {
            return None;
        }
        let inverse_depth = 1.0 / depth;
        let x = self.size / 2.0 + dot(relative, self.right) * self.focal * inverse_depth;
        let y = self.size / 2.0 - dot(relative, self.up) * self.focal * inverse_depth;
        Some((x, y, inverse_depth))
    }

    fn shade_face(
        &self,
        mesh: &Mesh,
        face: [u32; 3],
        material: crate::preview::obj::Material,
    ) -> Option<[u8; 3]> {
        let p0 = mesh.positions[face[0] as usize];
        let p1 = mesh.positions[face[1] as usize];
        let p2 = mesh.positions[face[2] as usize];

        let mut normal = normalize(cross(sub(p1, p0), sub(p2, p0)))?;
        let to_eye = normalize(sub(self.eye, p0))?;
        if dot(normal, to_eye) < 0.0 {
            normal = mul(normal, -1.0);
        }

        let light = normalize(LIGHT_DIRECTION)?;
        let diffuse = dot(normal, light).max(0.0);
        let highlight =
            normalize(add(light, to_eye))?.pipe(|half| dot(normal, half).max(0.0).powf(SHININESS));

        let diffuse_color = srgb_to_linear(material.diffuse);
        let specular_color = srgb_to_linear(material.specular);
        let mut linear = [0.0f32; 3];
        for channel in 0..3 {
            linear[channel] = diffuse_color[channel] * (AMBIENT + DIFFUSE * diffuse)
                + specular_color[channel] * SPECULAR * highlight;
        }
        let color = linear_to_srgb(linear);
        Some([
            (color[0] * 255.0).clamp(0.0, 255.0) as u8,
            (color[1] * 255.0).clamp(0.0, 255.0) as u8,
            (color[2] * 255.0).clamp(0.0, 255.0) as u8,
        ])
    }

    fn rasterize(
        &self,
        pixels: &mut [u8],
        depth: &mut [f32],
        triangle: [[f32; 3]; 3],
        color: [u8; 3],
    ) {
        let Some((ax, ay, inv_a)) = self.project(triangle[0]) else {
            return;
        };
        let Some((bx, by, inv_b)) = self.project(triangle[1]) else {
            return;
        };
        let Some((cx, cy, inv_c)) = self.project(triangle[2]) else {
            return;
        };

        let area = edge(ax, ay, bx, by, cx, cy);
        if area.abs() < 1e-6 {
            return;
        }

        let size = self.size as i32;
        let min_x = ax.min(bx).min(cx).floor().max(0.0) as i32;
        let max_x = ax.max(bx).max(cx).ceil().min((size - 1) as f32) as i32;
        let min_y = ay.min(by).min(cy).floor().max(0.0) as i32;
        let max_y = ay.max(by).max(cy).ceil().min((size - 1) as f32) as i32;
        if min_x > max_x || min_y > max_y {
            return;
        }

        for y in min_y..=max_y {
            let py = y as f32 + 0.5;
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let w0 = edge(bx, by, cx, cy, px, py) / area;
                let w1 = edge(cx, cy, ax, ay, px, py) / area;
                let w2 = edge(ax, ay, bx, by, px, py) / area;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }

                let inverse_depth = w0 * inv_a + w1 * inv_b + w2 * inv_c;
                let index = (y as usize) * (size as usize) + x as usize;
                if inverse_depth > depth[index] {
                    depth[index] = inverse_depth;
                    let offset = index * 4;
                    pixels[offset] = color[0];
                    pixels[offset + 1] = color[1];
                    pixels[offset + 2] = color[2];
                    pixels[offset + 3] = 255;
                }
            }
        }
    }
}

fn fit_distance(
    mesh: &Mesh,
    center: [f32; 3],
    eye_direction: [f32; 3],
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    focal: f32,
    size: f32,
) -> f32 {
    let mut distance = mesh.bounds.radius().max(0.001) * 3.0;
    let corners = mesh.bounds.corners();
    let half = size / 2.0;
    for _ in 0..8 {
        let eye = add(center, mul(eye_direction, distance));
        let mut max_x: f32 = 0.0;
        let mut max_y: f32 = 0.0;
        for corner in &corners {
            let relative = sub(*corner, eye);
            let depth = dot(relative, forward);
            if depth > NEAR_PLANE {
                max_x = max_x.max(dot(relative, right).abs() * focal / depth);
                max_y = max_y.max(dot(relative, up).abs() * focal / depth);
            }
        }
        let fill = half * 0.92;
        let factor = (max_x / fill).max(max_y / fill).max(0.05);
        distance = (distance * factor).clamp(0.001, 1.0e6);
    }
    distance
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mul(vector: [f32; 3], scalar: f32) -> [f32; 3] {
    [vector[0] * scalar, vector[1] * scalar, vector[2] * scalar]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(vector: [f32; 3]) -> Option<[f32; 3]> {
    let length = dot(vector, vector).sqrt();
    if length <= 1e-6 {
        None
    } else {
        Some(mul(vector, 1.0 / length))
    }
}

fn srgb_to_linear(color: [f32; 3]) -> [f32; 3] {
    color.map(|channel| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn linear_to_srgb(color: [f32; 3]) -> [f32; 3] {
    color.map(|channel| {
        if channel <= 0.003_130_8 {
            channel * 12.92
        } else {
            1.055 * channel.powf(1.0 / 2.4) - 0.055
        }
    })
}

trait Pipe: Sized {
    fn pipe<T>(self, function: impl FnOnce(Self) -> T) -> T {
        function(self)
    }
}

impl<T> Pipe for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::obj::{Bounds3, Material};

    fn triangle_mesh(depth: f32, material: Material) -> Mesh {
        let positions = vec![
            [-10.0, depth, -10.0],
            [10.0, depth, -10.0],
            [0.0, depth, 10.0],
        ];
        let mut bounds = Bounds3::empty();
        for position in &positions {
            bounds.include(*position);
        }
        Mesh {
            positions,
            faces: vec![[0, 1, 2]],
            materials: vec![Material::default(), material],
            face_material: vec![1],
            bounds,
        }
    }

    fn camera() -> OrbitCamera {
        OrbitCamera {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }

    #[test]
    fn renders_a_triangle_in_the_middle() {
        let mesh = triangle_mesh(0.0, Material::default());
        let image = render_model(&mesh, &camera(), 64, Quality::Draft).expect("render");
        let middle = image.get_pixel(32, 32);
        assert_eq!(middle[3], 255);
        assert!(middle[0] > 0 || middle[1] > 0 || middle[2] > 0);
    }

    #[test]
    fn keeps_the_near_triangle_when_two_overlap() {
        let near = triangle_mesh(
            0.0,
            Material {
                diffuse: [1.0, 0.0, 0.0],
                specular: [0.0; 3],
                alpha: 1.0,
            },
        );
        let far = triangle_mesh(
            5.0,
            Material {
                diffuse: [0.0, 0.0, 1.0],
                specular: [0.0; 3],
                alpha: 1.0,
            },
        );
        let mut mesh = near;
        let offset = mesh.positions.len() as u32;
        for (index, face) in far.faces.iter().enumerate() {
            mesh.positions.extend_from_slice(&far.positions);
            mesh.faces
                .push([face[0] + offset, face[1] + offset, face[2] + offset]);
            mesh.face_material.push(far.face_material[index]);
        }
        for material in &far.materials[1..] {
            mesh.materials.push(*material);
        }

        let image = render_model(&mesh, &camera(), 64, Quality::Draft).expect("render");
        let middle = image.get_pixel(32, 32);
        assert!(
            middle[0] > middle[2],
            "near red triangle should win: {middle:?}"
        );
    }

    #[test]
    fn final_quality_uses_the_requested_panel_size() {
        let mesh = triangle_mesh(0.0, Material::default());
        let image = render_model(&mesh, &camera(), 64, Quality::Final).expect("render");
        assert_eq!(image.dimensions(), (64, 64));
    }

    #[test]
    fn converts_to_a_render_image_with_bgra_bytes() {
        let image = RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
        let render_image = to_render_image(image);
        assert_eq!(render_image.size(0).width.0, 4);
        assert_eq!(render_image.size(0).height.0, 4);
        let bytes = render_image.as_bytes(0).expect("one frame");
        assert_eq!(&bytes[0..4], &[0, 0, 255, 255]);
    }
}
