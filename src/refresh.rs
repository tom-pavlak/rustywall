use std::time::Duration;

pub const NETWORK_RETRY_DELAY: Duration = Duration::from_secs(30);

pub struct StartupRetries {
    remaining: u8,
}

impl StartupRetries {
    pub fn new() -> Self {
        Self { remaining: 3 }
    }

    pub fn next_delay(&mut self, failed: bool, regular: Duration) -> Duration {
        if !failed {
            self.remaining = 0;
        }
        if self.remaining == 0 {
            return regular;
        }
        self.remaining -= 1;
        NETWORK_RETRY_DELAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_retries_are_bounded_and_end_after_success() {
        let regular = Duration::from_secs(300);
        let mut retries = StartupRetries::new();
        for _ in 0..3 {
            assert_eq!(retries.next_delay(true, regular), NETWORK_RETRY_DELAY);
        }
        assert_eq!(retries.next_delay(true, regular), regular);

        let mut retries = StartupRetries::new();
        assert_eq!(retries.next_delay(true, regular), NETWORK_RETRY_DELAY);
        assert_eq!(retries.next_delay(false, regular), regular);
        assert_eq!(retries.next_delay(true, regular), regular);
    }
}
