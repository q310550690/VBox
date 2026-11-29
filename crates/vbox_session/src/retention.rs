//! stage 会话/窗口的保留（释放）策略。

use std::time::Duration;

/// 窗口隐藏后如何处置 stage 会话/窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetentionPolicy {
    /// 隐藏即释放。
    ReleaseOnHide,
    /// 隐藏后保留 5 分钟。
    KeepFiveMinutes,
    /// 永不因隐藏而释放。
    Always,
}

/// `KeepFiveMinutes` 的保留时长。
const KEEP_FIVE_MINUTES: Duration = Duration::from_secs(5 * 60);

impl RetentionPolicy {
    /// 窗口隐藏后经过 `elapsed`，是否应该释放 stage 会话/窗口。
    pub fn should_release(self, elapsed: Duration) -> bool {
        match self {
            RetentionPolicy::ReleaseOnHide => true,
            RetentionPolicy::KeepFiveMinutes => elapsed >= KEEP_FIVE_MINUTES,
            RetentionPolicy::Always => false,
        }
    }

    /// 稳定的序列化名称（前端/配置使用）。
    pub fn as_str(self) -> &'static str {
        match self {
            RetentionPolicy::ReleaseOnHide => "releaseOnHide",
            RetentionPolicy::KeepFiveMinutes => "keep5m",
            RetentionPolicy::Always => "always",
        }
    }

    /// 解析名称，容忍大小写与首尾空白。
    pub fn parse(s: &str) -> Option<Self> {
        let normalized = s.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "releaseonhide" | "release-on-hide" | "release_on_hide" => {
                Some(RetentionPolicy::ReleaseOnHide)
            }
            "keep5m" | "keep-5m" | "keep_5m" | "keep5minutes" | "keep-5-minutes"
            | "keep_5_minutes" => Some(RetentionPolicy::KeepFiveMinutes),
            "always" => Some(RetentionPolicy::Always),
            _ => None,
        }
    }
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        RetentionPolicy::KeepFiveMinutes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_on_hide_always_releases() {
        let policy = RetentionPolicy::ReleaseOnHide;
        assert!(policy.should_release(Duration::ZERO));
        assert!(policy.should_release(Duration::from_secs(1)));
        assert!(policy.should_release(Duration::from_secs(24 * 60 * 60)));
    }

    #[test]
    fn keep_five_minutes_boundary() {
        let policy = RetentionPolicy::KeepFiveMinutes;
        assert!(!policy.should_release(Duration::ZERO));
        assert!(!policy.should_release(Duration::from_secs(299)));
        assert!(policy.should_release(Duration::from_secs(300)));
        assert!(policy.should_release(Duration::from_secs(301)));
        assert!(policy.should_release(Duration::from_secs(24 * 60 * 60)));
    }

    #[test]
    fn always_never_releases() {
        let policy = RetentionPolicy::Always;
        assert!(!policy.should_release(Duration::ZERO));
        assert!(!policy.should_release(Duration::from_secs(24 * 60 * 60)));
    }

    #[test]
    fn as_str_parse_roundtrip() {
        let all = [
            RetentionPolicy::ReleaseOnHide,
            RetentionPolicy::KeepFiveMinutes,
            RetentionPolicy::Always,
        ];
        for policy in all {
            assert_eq!(RetentionPolicy::parse(policy.as_str()), Some(policy));
        }

        assert_eq!(RetentionPolicy::ReleaseOnHide.as_str(), "releaseOnHide");
        assert_eq!(RetentionPolicy::KeepFiveMinutes.as_str(), "keep5m");
        assert_eq!(RetentionPolicy::Always.as_str(), "always");
    }

    #[test]
    fn parse_is_case_and_whitespace_tolerant() {
        assert_eq!(
            RetentionPolicy::parse("  releaseOnHide  "),
            Some(RetentionPolicy::ReleaseOnHide)
        );
        assert_eq!(
            RetentionPolicy::parse("KEEP5M"),
            Some(RetentionPolicy::KeepFiveMinutes)
        );
        assert_eq!(
            RetentionPolicy::parse("\tAlways\n"),
            Some(RetentionPolicy::Always)
        );
        assert_eq!(RetentionPolicy::parse("bogus"), None);
        assert_eq!(RetentionPolicy::parse(""), None);
    }
}
