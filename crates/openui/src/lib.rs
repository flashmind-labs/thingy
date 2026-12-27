//! OpenUI Lang, the language of the `openui` blocks in the assistant's
//! replies: [`parse`] checks a block before the server keeps it. The desktop
//! draws blocks with `@openuidev/react-lang`; this is ported from the parser
//! under it, `@openuidev/lang-core`, with Thingy's component library, so both
//! accept the same blocks and name the same problems.
//!
//! ```
//! let parsed = thingy_openui::parse("root = Stack([Text(\"Hi \" + $name)])");
//! assert!(parsed.has_root && parsed.errors.is_empty());
//! ```

mod ast;
mod expr;
mod lexer;
mod materialize;
mod parser;
mod schema;
mod source;
mod validate;
mod value;

pub use parser::{Parsed, parse};
pub use schema::{Component, Param, Shape};
