/// Why a message was not sanitized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The input is larger than allowed.
    #[error("the message body is too large")]
    InputTooLarge,
    /// Elements are nested too deeply.
    #[error("the message nests elements too deeply")]
    TooDeep,
    /// The message holds too many nodes.
    #[error("the message holds too many nodes")]
    TooManyNodes,
    /// A tag, or the message as a whole, holds too many attributes.
    #[error("the message holds too many attributes")]
    TooManyAttributes,
    /// Repetition would expand the content far beyond the input size.
    #[error("the message expands too far")]
    OutputTooLarge,
}

impl Error {
    /// A stable identifier for logs and APIs.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::InputTooLarge => "input_too_large",
            Self::TooDeep => "too_deep",
            Self::TooManyNodes => "too_many_nodes",
            Self::TooManyAttributes => "too_many_attributes",
            Self::OutputTooLarge => "output_too_large",
        }
    }
}
