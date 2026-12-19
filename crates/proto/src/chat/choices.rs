//! Questions the assistant asks with a few answers to click.
//!
//! `ask_user` shows a `ChoiceAsk` card (`DeviceQuery::Choice`) and the turn
//! waits; the app answers with `AnswerChoice`. A message the user sends into
//! the turn meanwhile answers it too, so apps that show no card answer by
//! typing.

ffi_structs! {
    /// The card of an `ask_user` call: a question and two to six answers.
    pub struct ChoiceAsk {
        pub question: String,
        pub options: Vec<ChoiceOption>,
        /// Whether the user may pick several before sending.
        pub multi_select: bool,
    }

    /// One answer on a choice card.
    pub struct ChoiceOption {
        pub label: String,
        /// A short line under the label, empty when there is none.
        pub description: String,
    }
}

ffi_enum! {
    /// The user's answer to a `ChoiceAsk`: the options picked, by their
    /// place in `options`, or words of their own.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum ChoiceAnswer {
        0 Picked { options: Vec<u32> }
        1 Typed { text: String }
    }
}
