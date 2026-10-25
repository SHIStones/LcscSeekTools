//! Reader for the OBJ the LCEDA 3D preview serves.
//!
//! The endpoint returns one OBJ whose MTL blocks are inlined (`newmtl`, `Kd`,
//! `Ks`, `d`, `endmtl` between the vertex and face lines) and whose faces
//! reference vertices only (`f 1// 2// 3//`). Every triangle keeps the index of
//! its material, so the renderer can shade the gold pins, the dark body and the
//! printed logo separately.

use std::collections::HashMap;

/// One MTL material as far as the preview needs it.
#[derive(Debug, Clone, Copy)]
pub struct Material {
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub alpha: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            diffuse: [0.6, 0.6, 0.6],
            specular: [0.0, 0.0, 0.0],
            alpha: 1.0,
        }
    }
}

/// An axis-aligned box around the model, in the model's own units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds3 {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Bounds3 {
    pub fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }

    pub fn include(&mut self, point: [f32; 3]) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(point[axis]);
            self.max[axis] = self.max[axis].max(point[axis]);
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.min.iter().all(|value| value.is_finite())
            || !self.max.iter().all(|value| value.is_finite())
    }

    pub fn center(&self) -> [f32; 3] {
        [
            (self.min[0] + self.max[0]) / 2.0,
            (self.min[1] + self.max[1]) / 2.0,
            (self.min[2] + self.max[2]) / 2.0,
        ]
    }

    pub fn size(&self) -> [f32; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    /// Half the diagonal, which is the radius of a sphere around the model.
    pub fn radius(&self) -> f32 {
        let size = self.size();
        (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt() / 2.0
    }

    pub fn corners(&self) -> [[f32; 3]; 8] {
        [
            [self.min[0], self.min[1], self.min[2]],
            [self.max[0], self.min[1], self.min[2]],
            [self.min[0], self.max[1], self.min[2]],
            [self.max[0], self.max[1], self.min[2]],
            [self.min[0], self.min[1], self.max[2]],
            [self.max[0], self.min[1], self.max[2]],
            [self.min[0], self.max[1], self.max[2]],
            [self.max[0], self.max[1], self.max[2]],
        ]
    }
}

/// The triangles of one component, ready for the software renderer.
#[derive(Debug, Clone)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub faces: Vec<[u32; 3]>,
    pub materials: Vec<Material>,
    /// One entry per face, indexing [`Mesh::materials`].
    pub face_material: Vec<u16>,
    pub bounds: Bounds3,
}

impl Mesh {
    pub fn triangle_count(&self) -> usize {
        self.faces.len()
    }
}

/// Reads the inline OBJ/MTL the preview endpoint returns.
///
/// Lines that cannot be understood are skipped rather than failing the whole
/// model: the endpoint occasionally carries helpers the preview does not need.
pub fn parse_obj(text: &str) -> Result<Mesh, String> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    let mut face_material: Vec<u16> = Vec::new();
    let mut materials: Vec<Material> = vec![Material::default()];
    let mut material_names: HashMap<String, u16> = HashMap::new();
    let mut current_material: u16 = 0;
    let mut last_defined_material: usize = 0;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };

        match keyword {
            "v" => {
                let mut vertex = [0.0f32; 3];
                let mut valid = true;
                for slot in &mut vertex {
                    match parts.next().and_then(|value| value.parse::<f32>().ok()) {
                        Some(number) if number.is_finite() => *slot = number,
                        _ => {
                            valid = false;
                            break;
                        }
                    }
                }
                if valid {
                    positions.push(vertex);
                }
            }
            "f" => {
                let mut corners: Vec<u32> = Vec::new();
                for token in parts {
                    let head = token.split('/').next().unwrap_or_default();
                    let Ok(raw) = head.parse::<i64>() else {
                        // A stray token (some exporters append helpers) is not
                        // a vertex reference; keep the indices already read.
                        continue;
                    };
                    let resolved = if raw < 0 {
                        positions.len() as i64 + raw
                    } else {
                        raw - 1
                    };
                    if resolved < 0 || resolved as usize >= positions.len() {
                        corners.clear();
                        break;
                    }
                    corners.push(resolved as u32);
                }
                if corners.len() >= 3 {
                    for index in 1..corners.len() - 1 {
                        faces.push([corners[0], corners[index], corners[index + 1]]);
                        face_material.push(current_material);
                    }
                }
            }
            "newmtl" => {
                let name = parts.next().unwrap_or("material").to_string();
                let index = materials.len() as u16;
                materials.push(Material::default());
                material_names.insert(name, index);
                last_defined_material = index as usize;
                current_material = index;
            }
            "usemtl" => {
                let name = parts.next().unwrap_or_default();
                current_material = match material_names.get(name) {
                    Some(index) => *index,
                    None => {
                        let index = materials.len() as u16;
                        materials.push(Material::default());
                        material_names.insert(name.to_string(), index);
                        index
                    }
                };
            }
            "Kd" => {
                if let Some(color) = read_color(parts) {
                    materials[last_defined_material].diffuse = color;
                }
            }
            "Ks" => {
                if let Some(color) = read_color(parts) {
                    materials[last_defined_material].specular = color;
                }
            }
            "d" => {
                if let Some(value) = parts.next().and_then(|value| value.parse::<f32>().ok()) {
                    if value.is_finite() {
                        materials[last_defined_material].alpha = value.clamp(0.0, 1.0);
                    }
                }
            }
            _ => {}
        }
    }

    if faces.is_empty() {
        return Err("the 3D model has no triangles".to_string());
    }

    // LCEDA authors the model with +Y up; the renderer works in a Z-up frame.
    // The rotation keeps handedness, so the face winding stays valid.
    for position in &mut positions {
        *position = [position[0], -position[2], position[1]];
    }

    let mut bounds = Bounds3::empty();
    for position in &positions {
        bounds.include(*position);
    }
    if bounds.is_empty() {
        return Err("the 3D model has no vertices".to_string());
    }

    Ok(Mesh {
        positions,
        faces,
        materials,
        face_material,
        bounds,
    })
}

fn read_color<'a>(mut parts: impl Iterator<Item = &'a str>) -> Option<[f32; 3]> {
    let mut color = [0.0f32; 3];
    for slot in &mut color {
        let value = parts.next()?.parse::<f32>().ok()?;
        if !value.is_finite() {
            return None;
        }
        *slot = value;
    }
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = "\
v 0 0 0
v 10 0 0
v 10 10 0
v 0 10 0
newmtl gold
Ka 1 1 1
Kd 0.96 0.88 0.6
Ks 0.75 0.75 0.75
d 1.0
endmtl
newmtl body
Kd 0.22 0.22 0.22
usemtl gold
f 1// 2// 3//
f 1// 3// 4//
usemtl body
f -4// -3// -2//
";

    #[test]
    fn reads_inline_materials_and_triangles() {
        let mesh = parse_obj(MODEL).expect("parse model");
        assert_eq!(mesh.positions.len(), 4);
        assert_eq!(mesh.faces.len(), 3);
        assert_eq!(mesh.triangle_count(), 3);
        assert_eq!(mesh.materials.len(), 3);

        assert!((mesh.materials[1].diffuse[0] - 0.96).abs() < 1e-6);
        assert!((mesh.materials[2].diffuse[0] - 0.22).abs() < 1e-6);
        assert_eq!(mesh.face_material, vec![1, 1, 2]);
    }

    #[test]
    fn triangulates_quads() {
        let quad = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
        let mesh = parse_obj(quad).expect("parse quad");
        assert_eq!(mesh.faces, vec![[0, 1, 2], [0, 2, 3]]);
    }

    #[test]
    fn computes_the_bounds_of_the_model_in_the_preview_frame() {
        let mesh = parse_obj(MODEL).expect("parse model");
        assert_eq!(mesh.bounds.min, [0.0, 0.0, 0.0]);
        assert_eq!(mesh.bounds.max, [10.0, 0.0, 10.0]);
        assert_eq!(mesh.bounds.center(), [5.0, 0.0, 5.0]);
    }

    #[test]
    fn skips_malformed_lines_instead_of_failing() {
        let text = "v 0 0 0\nv nope 1 2\nv 1 0 0\nv 0 1 0\nf 1 2 3 extra\nf 1 99 3\n";
        let mesh = parse_obj(text).expect("parse the usable faces");
        assert_eq!(mesh.faces.len(), 1);
    }

    #[test]
    fn rejects_a_mesh_without_faces() {
        assert!(parse_obj("v 0 0 0\nv 1 0 0\n").is_err());
    }
}
