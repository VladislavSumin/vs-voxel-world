use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::{Mesh, Vec3},
};
use vs_world::CubeFace;

/// Каждый индекс выбирает позицию и нормаль одной вершины.
#[derive(Default)]
pub(crate) struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl MeshData {
    pub(super) fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub(super) fn push_face(&mut self, origin: Vec3, size: f32, face: CubeFace) {
        let geometry = FaceGeometry::from(face);
        // Нормаль вычисляем по единичным рёбрам до масштабирования.
        let normal = geometry.edge_u.cross(geometry.edge_v);
        let corner = origin + geometry.corner * size;
        let edge_u = geometry.edge_u * size;
        let edge_v = geometry.edge_v * size;
        let base = u32::try_from(self.positions.len()).expect("Mesh vertex index exceeds u32");
        let corners = [
            corner,
            corner + edge_u,
            corner + edge_u + edge_v,
            corner + edge_v,
        ];
        self.positions
            .extend(corners.map(|corner| corner.to_array()));
        self.normals.extend([normal.to_array(); 4]);
        self.indices.extend([0, 1, 2, 2, 3, 0].map(|i| base + i));
    }
}

impl From<MeshData> for Mesh {
    fn from(data: MeshData) -> Self {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals)
        .with_inserted_indices(Indices::U32(data.indices))
    }
}

/// Грань единичного куба при взгляде снаружи.
///
/// ```text
///        3 ────── 2
///        ↑        │
/// edge_v │        │
///        0 ─────→ 1
///          edge_u
/// ```
struct FaceGeometry {
    /// Позиция вершины 0 относительно начала куба.
    corner: Vec3,
    /// Единичный вектор от вершины 0 к вершине 1.
    edge_u: Vec3,
    /// Единичный вектор от вершины 0 к вершине 3.
    edge_v: Vec3,
}

impl From<CubeFace> for FaceGeometry {
    fn from(face: CubeFace) -> Self {
        // На противоположных гранях меняем рёбра местами, чтобы нормаль смотрела наружу.
        let (corner, edge_u, edge_v) = match face {
            CubeFace::PosX => (Vec3::X, Vec3::Y, Vec3::Z),
            CubeFace::NegX => (Vec3::ZERO, Vec3::Z, Vec3::Y),
            CubeFace::PosY => (Vec3::Y, Vec3::Z, Vec3::X),
            CubeFace::NegY => (Vec3::ZERO, Vec3::X, Vec3::Z),
            CubeFace::PosZ => (Vec3::Z, Vec3::X, Vec3::Y),
            CubeFace::NegZ => (Vec3::ZERO, Vec3::Y, Vec3::X),
        };
        Self {
            corner,
            edge_u,
            edge_v,
        }
    }
}
