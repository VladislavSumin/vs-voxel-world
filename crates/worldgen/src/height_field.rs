use opensimplex2::smooth::noise2;

const HORIZONTAL_SCALE: f64 = 64.0;
const BASE_HEIGHT: f32 = 128.0;
const AMPLITUDE: f32 = 8.0;

/// Высота поверхности по одному слою двумерного шума OpenSimplex2S.
/// Каждая точка вычисляется независимо от порядка запросов.
#[derive(Clone)]
pub struct HeightField {
    /// Задаёт рисунок рельефа во всём мире.
    pub seed: i64,
}

impl HeightField {
    /// Возвращает высоту поверхности от 120 до 136 м по глобальным координатам X и Z.
    /// При высоте `h` верхний блок грунта занимает ячейку с индексом Y = `h - 1`.
    pub fn height_at(&self, x: i32, z: i32) -> u16 {
        // Берём центр метровой ячейки. Вдали от начала мира соседние глобальные
        // координаты могут совпасть при переводе в f32, поэтому используем f64.
        let x = (f64::from(x) + 0.5) / HORIZONTAL_SCALE;
        let z = (f64::from(z) + 0.5) / HORIZONTAL_SCALE;
        let noise = noise2(self.seed, x, z).clamp(-1.0, 1.0);
        (BASE_HEIGHT + AMPLITUDE * noise).round() as u16
    }
}

#[cfg(test)]
mod tests {
    use super::HeightField;

    #[test]
    fn heights_are_reproducible_and_use_both_halves_of_the_seed() {
        let points = [(-47, 8), (-16, -31), (-1, 0), (0, 0), (15, 16), (63, -4)];
        let field = HeightField { seed: 42 };
        let heights = points.map(|(x, z)| field.height_at(x, z));

        for seed in [field.seed ^ 1, field.seed ^ (1 << 32)] {
            let other = HeightField { seed };
            assert_ne!(heights, points.map(|(x, z)| other.height_at(x, z)));
        }

        let repeated = HeightField { seed: field.seed };
        for ((x, z), expected) in points.into_iter().zip(heights).rev() {
            assert_eq!(repeated.height_at(x, z), expected);
        }
    }

    #[test]
    fn surface_stays_within_the_height_range() {
        for seed in [i64::MIN, 0, i64::MAX] {
            let field = HeightField { seed };
            for z in (-128..128).step_by(8) {
                for x in (-128..128).step_by(8) {
                    let height = field.height_at(x, z);
                    assert!(
                        (120..=136).contains(&height),
                        "{seed} at ({x}, {z}): {height}"
                    );
                }
            }
        }
    }

    #[test]
    fn heights_vary_along_both_axes_near_world_limits() {
        let field = HeightField { seed: -1 };
        // На каждом краю диапазона все 64 координаты совпали бы в f32.
        for (edge, step) in [(i32::MIN, 1), (i32::MAX, -1)] {
            let start = field.height_at(edge, edge);
            assert!((1..64).any(|i| field.height_at(edge + i * step, edge) != start));
            assert!((1..64).any(|i| field.height_at(edge, edge + i * step) != start));
        }
    }
}
