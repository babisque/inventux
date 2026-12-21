const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
const DISPLAYS_AS_1024: f64 = 1023.95;

pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= DISPLAYS_AS_1024 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_sizes_are_shown_in_bytes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
    }

    #[test]
    fn sizes_use_binary_units() {
        assert_eq!(human_size(1024), "1.0 KiB");
        assert_eq!(human_size(314572800), "300.0 MiB");
        assert_eq!(human_size(240057409536), "223.6 GiB");
        assert_eq!(human_size(2 * 1024_u64.pow(4)), "2.0 TiB");
    }

    #[test]
    fn rounding_moves_to_the_next_unit() {
        assert_eq!(human_size(1024 * 1024 - 1), "1.0 MiB");
        assert_eq!(human_size(1024_u64.pow(3) - 1), "1.0 GiB");
    }

    #[test]
    fn largest_size_does_not_overflow_the_units() {
        assert_eq!(human_size(u64::MAX), "16.0 EiB");
    }
}
