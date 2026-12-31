use std::time::Duration;

pub const PARK_AFTER: Duration = Duration::from_secs(60);
const RESTING_PAGE: &str = "data:text/html;charset=utf-8,%3C!doctype%20html%3E%3Ctitle%3ESoundscape%3C%2Ftitle%3E%3Cbody%3E%3C%2Fbody%3E";

pub fn resting_page() -> url::Url {
    url::Url::parse(RESTING_PAGE).expect("resting page")
}

pub fn park_after(value: Option<&str>) -> Duration {
    value
        .and_then(|text| text.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(PARK_AFTER)
}

pub fn should_park(hidden_for: Option<Duration>, parked: bool, wait: Duration) -> bool {
    !parked && hidden_for.is_some_and(|hidden| hidden >= wait)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rests_the_page_only_after_a_while_hidden() {
        let wait = Duration::from_secs(60);
        assert!(should_park(Some(Duration::from_secs(61)), false, wait));
        assert!(!should_park(Some(Duration::from_secs(10)), false, wait));
        assert!(!should_park(Some(Duration::from_secs(61)), true, wait));
        assert!(!should_park(None, false, wait));
        assert_eq!(park_after(Some("5")), Duration::from_secs(5));
        assert_eq!(park_after(Some("x")), PARK_AFTER);
        assert_eq!(park_after(None), PARK_AFTER);
        assert_eq!(resting_page().scheme(), "data");
    }
}
