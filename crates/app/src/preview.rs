//! The rendered view of a Markdown file, shown beside its text.


/// Where `at` falls among `points`, given as (from, to) pairs growing together: between
/// two of them it is carried over in proportion.
pub fn interpolate(points: impl Iterator<Item = (f32, f32)>, at: f32) -> f32 {
    let mut previous: Option<(f32, f32)> = None;
    for (from, to) in points {
        if at <= from {
            return match previous {
                Some((start, value)) if from > start => {
                    value + (at - start) / (from - start) * (to - value)
                }
                _ => to,
            };
        }
        previous = Some((from, to));
    }
    previous.map_or(0.0, |(_, to)| to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_carry_over_between_the_two_views() {
        let starts = [(0.0, 0.0), (10.0, 300.0), (20.0, 400.0)];
        let y_of = |line: f32| interpolate(starts.into_iter(), line);
        let line_of = |y: f32| interpolate(starts.into_iter().map(|(line, y)| (y, line)), y);
        assert_eq!(y_of(5.0), 150.0);
        assert_eq!(y_of(15.0), 350.0);
        assert_eq!(y_of(99.0), 400.0);
        assert_eq!(y_of(f32::INFINITY), 400.0);
        assert_eq!(line_of(350.0), 15.0);
        assert_eq!(line_of(y_of(7.5)), 7.5);
        assert_eq!(interpolate(std::iter::empty(), 3.0), 0.0);
    }
}
