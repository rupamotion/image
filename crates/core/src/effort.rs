/// How hard an encoder works to make the output small. Every level is lossless
/// where the format is; higher levels only spend more time searching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Effort {
    /// Quick, good compression.
    Fast,
    /// Balanced: tries several strategies and keeps the smallest.
    #[default]
    Default,
    /// Tries every strategy. Several times slower than `Default`.
    Max,
}

impl Effort {
    /// Parses `fast`, `default` or `max`, ignoring case.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Fast, Self::Default, Self::Max]
            .into_iter()
            .find(|effort| effort.name().eq_ignore_ascii_case(name))
    }

    /// `fast`, `default` or `max`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Default => "default",
            Self::Max => "max",
        }
    }
}
