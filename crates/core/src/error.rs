use core::fmt;

/// Result type used across Rupamotion Image.
pub type Result<T, E = Error> = core::result::Result<T, E>;

/// Every way an operation can fail.
///
/// Malformed input is always reported as an error, never as a panic.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The input bytes do not match any known format.
    UnknownFormat,
    /// The format is known but this build cannot handle it.
    UnsupportedFormat,
    /// The input is damaged or does not follow its format's specification.
    Malformed {
        /// Short, static description of what is wrong.
        reason: &'static str,
    },
    /// The input ends before the data its header announces.
    Truncated,
    /// The input uses a valid but unsupported feature of its format.
    UnsupportedFeature {
        /// Short, static description of the feature.
        feature: &'static str,
    },
    /// The image cannot be stored in the requested format, for example because
    /// it is larger than the format allows.
    Unrepresentable {
        /// Short, static description of why.
        reason: &'static str,
    },
    /// The image is larger than the configured [`Limits`](crate::Limits) allow.
    LimitExceeded(LimitKind),
    /// Width or height is zero.
    EmptyImage,
    /// A pixel buffer has the wrong length for its dimensions and pixel format.
    BufferSizeMismatch {
        /// Length the dimensions require, in bytes.
        expected: usize,
        /// Length that was given, in bytes.
        actual: usize,
    },
    /// Memory for the image could not be allocated.
    OutOfMemory,
    /// A bug in Rupamotion Image, caught by a self-check before producing a
    /// wrong result. Please report it.
    Internal {
        /// Short, static description of the failed check.
        reason: &'static str,
    },
}

/// Which limit was exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LimitKind {
    /// Width is above [`Limits::max_width`](crate::Limits::max_width).
    Width,
    /// Height is above [`Limits::max_height`](crate::Limits::max_height).
    Height,
    /// Width × height is above [`Limits::max_pixels`](crate::Limits::max_pixels).
    Pixels,
    /// The pixel buffer would be above
    /// [`Limits::max_alloc_bytes`](crate::Limits::max_alloc_bytes) or the address space.
    Memory,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat => f.write_str("unknown image format"),
            Self::UnsupportedFormat => f.write_str("image format is not supported by this build"),
            Self::Malformed { reason } => write!(f, "malformed image: {reason}"),
            Self::Truncated => f.write_str("image data ends unexpectedly"),
            Self::UnsupportedFeature { feature } => write!(f, "unsupported feature: {feature}"),
            Self::Unrepresentable { reason } => {
                write!(f, "image cannot be stored in this format: {reason}")
            }
            Self::LimitExceeded(kind) => write!(f, "image exceeds the {kind} limit"),
            Self::EmptyImage => f.write_str("image width and height must be non-zero"),
            Self::BufferSizeMismatch { expected, actual } => {
                write!(f, "pixel buffer is {actual} bytes, expected {expected}")
            }
            Self::OutOfMemory => f.write_str("not enough memory for the image"),
            Self::Internal { reason } => {
                write!(f, "internal error ({reason}); please report this as a bug")
            }
        }
    }
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Width => "width",
            Self::Height => "height",
            Self::Pixels => "pixel count",
            Self::Memory => "memory",
        })
    }
}

impl std::error::Error for Error {}
