//! Thingy's component library as the parser sees it: the components, their
//! positional parameters and the shape each parameter takes, as compiled
//! from the library's JSON schema (`apps/desktop/src/ui/openui-library.tsx`).
//! Also the built-in calls every library has.

use strum::{AsRefStr, Display, EnumString, VariantArray};

/// The components the desktop draws, in the library's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, AsRefStr, Display, EnumString, VariantArray)]
pub enum Component {
    Stack,
    Grid,
    Split,
    Section,
    Card,
    Divider,
    Tabs,
    Tab,
    Heading,
    Text,
    Image,
    Badge,
    Callout,
    Stat,
    List,
    Row,
    #[strum(serialize = "KV")]
    Kv,
    ProductRow,
    Cards,
    ProductCard,
    PlaceCard,
    MediaCard,
    EventCard,
    Table,
    BarChart,
    Bar,
    LineChart,
    Line,
    StockChart,
    Timeline,
    Event,
    Map,
    Pin,
    Actions,
    Button,
    Link,
    Form,
    Input,
    TextArea,
    Select,
    Toggle,
    Choice,
}

/// The component a block's entry must be when it has no `root` statement.
pub(crate) const ROOT_COMPONENT: Component = Component::Stack;

/// One positional parameter of a component.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Param {
    pub name: &'static str,
    pub required: bool,
    pub shape: Shape,
}

/// What a parameter accepts, as validation checks it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// Anything (`z.any()`).
    Any,
    /// Text or a number, not checked.
    Scalar,
    Str,
    Num,
    Bool,
    /// One of these strings.
    Enum(&'static [&'static str]),
    List(&'static Shape),
    /// One of these components only.
    Components(&'static [Component]),
    /// A plain object with these fields, none of them required.
    Object(&'static [Param]),
    /// A union with data in it (`string | number | Badge`, an action), not checked.
    Union,
}

/// The tones a `Tone` argument takes.
const TONES: &[&str] = &["ok", "warn", "err", "accent", "muted"];

const TONE: Shape = Shape::Enum(TONES);
const ANY_LIST: Shape = Shape::List(&Shape::Any);
const STR_LIST: Shape = Shape::List(&Shape::Str);

/// A component's parameters as a static slice.
macro_rules! params {
    ($($param:expr),* $(,)?) => {{
        const PARAMS: &[Param] = &[$($param),*];
        PARAMS
    }};
}

const fn param(name: &'static str, required: bool, shape: Shape) -> Param {
    Param {
        name,
        required,
        shape,
    }
}

/// What a card may say besides its title and page.
const PRODUCT: &[Param] = &[
    param("store", false, Shape::Str),
    param("price", false, Shape::Num),
    param("was", false, Shape::Num),
    param("currency", false, Shape::Str),
    param("image", false, Shape::Str),
    param("rating", false, Shape::Num),
    param("reviews", false, Shape::Num),
    param("note", false, Shape::Str),
];
const PLACE: &[Param] = &[
    param("subtitle", false, Shape::Str),
    param("facts", false, STR_LIST),
    param("image", false, Shape::Str),
    param("rating", false, Shape::Num),
    param("reviews", false, Shape::Num),
    param("note", false, Shape::Str),
    param("address", false, Shape::Str),
    param("lat", false, Shape::Num),
    param("lng", false, Shape::Num),
    param("hours", false, Shape::Str),
    param("open", false, Shape::Bool),
    param("booking", false, Shape::Str),
];
const MEDIA: &[Param] = &[
    param("subtitle", false, Shape::Str),
    param("facts", false, STR_LIST),
    param("image", false, Shape::Str),
    param("rating", false, Shape::Num),
    param("reviews", false, Shape::Num),
    param("note", false, Shape::Str),
    param("year", false, Shape::Num),
    param("creator", false, Shape::Str),
    param("watch", false, Shape::Str),
    param("watchUrl", false, Shape::Str),
];
const EVENT: &[Param] = &[
    param("subtitle", false, Shape::Str),
    param("facts", false, STR_LIST),
    param("image", false, Shape::Str),
    param("rating", false, Shape::Num),
    param("reviews", false, Shape::Num),
    param("note", false, Shape::Str),
    param("start", false, Shape::Str),
    param("venue", false, Shape::Str),
    param("tickets", false, Shape::Str),
];

impl Component {
    /// Every component, in the library's order.
    pub const ALL: &'static [Component] = Self::VARIANTS;

    /// The component's parameters, in positional order.
    pub fn params(self) -> &'static [Param] {
        use Component::*;

        match self {
            Stack => params![
                param("children", true, ANY_LIST),
                param("direction", false, Shape::Enum(&["column", "row"])),
                param("gap", false, Shape::Enum(&["s", "m", "l"])),
            ],
            Grid => params![
                param("children", true, ANY_LIST),
                param("columns", false, Shape::Num)
            ],
            Split => params![
                param("main", true, ANY_LIST),
                param("side", true, ANY_LIST),
                param("ratio", false, Shape::Enum(&["1:1", "2:1", "3:1"])),
            ],
            Section => params![
                param("title", true, Shape::Str),
                param("children", true, ANY_LIST),
                param("open", false, Shape::Bool),
            ],
            Card => params![param("children", true, ANY_LIST)],
            Divider => params![],
            Tabs => params![param("tabs", true, Shape::List(&Shape::Components(&[Tab])))],
            Tab => params![
                param("label", true, Shape::Str),
                param("children", true, ANY_LIST)
            ],
            Heading => params![
                param("title", true, Shape::Str),
                param("subtitle", false, Shape::Str)
            ],
            Text | Badge => params![
                param("text", true, Shape::Scalar),
                param("tone", false, TONE)
            ],
            Image => params![
                param("url", true, Shape::Str),
                param("alt", false, Shape::Str),
                param("caption", false, Shape::Str),
                param("height", false, Shape::Num),
            ],
            Callout => params![
                param("tone", true, TONE),
                param("text", true, Shape::Str),
                param("title", false, Shape::Str)
            ],
            Stat => params![
                param("label", true, Shape::Str),
                param("value", true, Shape::Scalar),
                param("detail", false, Shape::Str),
                param("tone", false, TONE),
            ],
            List => params![param(
                "rows",
                true,
                Shape::List(&Shape::Components(&[Row, Kv, ProductRow]))
            )],
            Row => params![
                param("title", true, Shape::Str),
                param("subtitle", false, Shape::Str),
                param("badge", false, Shape::Scalar),
                param("tone", false, TONE),
            ],
            ProductRow => params![
                param("title", true, Shape::Str),
                param("url", true, Shape::Str),
                param("subtitle", false, Shape::Str),
                param("price", false, Shape::Scalar),
                param("image", false, Shape::Str),
                param("badge", false, Shape::Scalar),
                param("tone", false, TONE),
            ],
            Cards => params![param(
                "cards",
                true,
                Shape::List(&Shape::Components(&[
                    ProductCard,
                    PlaceCard,
                    MediaCard,
                    EventCard
                ]))
            )],
            ProductCard => params![
                param("title", true, Shape::Str),
                param("url", true, Shape::Str),
                param("details", false, Shape::Object(PRODUCT)),
            ],
            PlaceCard => params![
                param("title", true, Shape::Str),
                param("url", true, Shape::Str),
                param("details", false, Shape::Object(PLACE)),
            ],
            MediaCard => params![
                param("title", true, Shape::Str),
                param("url", true, Shape::Str),
                param("details", false, Shape::Object(MEDIA)),
            ],
            EventCard => params![
                param("title", true, Shape::Str),
                param("url", true, Shape::Str),
                param("details", false, Shape::Object(EVENT)),
            ],
            Kv => params![
                param("label", true, Shape::Str),
                param("value", true, Shape::Scalar),
                param("tone", false, TONE)
            ],
            Table => params![
                param("columns", true, STR_LIST),
                param("rows", true, Shape::List(&Shape::List(&Shape::Union)))
            ],
            BarChart => params![
                param("title", true, Shape::Str),
                param("bars", true, Shape::List(&Shape::Components(&[Bar])))
            ],
            Bar => params![
                param("label", true, Shape::Str),
                param("value", true, Shape::Num),
                param("after", false, Shape::Union),
                param("tone", false, TONE),
            ],
            LineChart => params![
                param("title", true, Shape::Str),
                param("lines", true, Shape::List(&Shape::Components(&[Line]))),
                param("unit", false, Shape::Str),
                param("labels", false, STR_LIST),
                param("kind", false, Shape::Enum(&["line", "bar"])),
            ],
            StockChart => params![
                param("symbols", true, STR_LIST),
                param(
                    "range",
                    false,
                    Shape::Enum(&["1d", "5d", "1mo", "6mo", "ytd", "1y", "5y", "max"])
                ),
            ],
            Line => params![
                param("name", true, Shape::Str),
                param("points", true, ANY_LIST)
            ],
            Timeline => params![param(
                "events",
                true,
                Shape::List(&Shape::Components(&[Event]))
            )],
            Event => params![
                param("time", true, Shape::Str),
                param("title", true, Shape::Str),
                param("detail", false, Shape::Str),
                param("tone", false, TONE),
            ],
            Map => params![
                param("pins", true, Shape::List(&Shape::Components(&[Pin]))),
                param("selected", false, Shape::Str),
                param("title", false, Shape::Str),
                param("height", false, Shape::Num),
            ],
            Pin => params![
                param("label", true, Shape::Str),
                param("lat", true, Shape::Num),
                param("lng", true, Shape::Num),
                param("detail", false, Shape::Str),
                param("tone", false, TONE),
                param("id", false, Shape::Scalar),
            ],
            Actions => params![param(
                "buttons",
                true,
                Shape::List(&Shape::Components(&[Button, Link]))
            )],
            Button => params![
                param("label", true, Shape::Str),
                param("action", false, Shape::Union),
                param(
                    "variant",
                    false,
                    Shape::Enum(&["primary", "secondary", "quiet", "danger"])
                ),
            ],
            Link => params![
                param("label", true, Shape::Str),
                param("url", true, Shape::Str)
            ],
            Form => params![
                param("name", true, Shape::Str),
                param("fields", true, ANY_LIST),
                param("submitLabel", false, Shape::Str)
            ],
            Input => params![
                param("name", true, Shape::Str),
                param("label", true, Shape::Str),
                param("value", false, Shape::Str),
                param("placeholder", false, Shape::Str),
                param("required", false, Shape::Bool),
            ],
            TextArea => params![
                param("name", true, Shape::Str),
                param("label", true, Shape::Str),
                param("value", false, Shape::Str),
                param("placeholder", false, Shape::Str),
                param("rows", false, Shape::Num),
            ],
            Select => params![
                param("name", true, Shape::Str),
                param("label", true, Shape::Str),
                param("options", true, STR_LIST),
                param("value", false, Shape::Str),
            ],
            Toggle => params![
                param("name", true, Shape::Str),
                param("label", true, Shape::Str),
                param("description", false, Shape::Str),
                param("on", false, Shape::Bool),
            ],
            Choice => params![
                param("name", true, Shape::Str),
                param("label", true, Shape::Str),
                param("options", true, STR_LIST),
                param("suggested", false, Shape::Str),
                param("value", false, Shape::Str),
            ],
        }
    }

    /// The signature the parser's errors show: `Name(a*: string, b: number)`,
    /// with `*` on the required parameters.
    pub(crate) fn error_signature(self) -> String {
        let params: Vec<String> = self
            .params()
            .iter()
            .map(|param| {
                let name = if param.required {
                    format!("{}*", param.name)
                } else {
                    param.name.to_owned()
                };
                match param.shape.type_name() {
                    Some(type_name) => format!("{name}: {type_name}"),
                    None => name,
                }
            })
            .collect();

        format!("{self}({})", params.join(", "))
    }
}

impl Shape {
    /// The type an error signature names, when the schema names one.
    fn type_name(self) -> Option<String> {
        match self {
            Shape::Str => Some("string".into()),
            Shape::Num => Some("number".into()),
            Shape::Bool => Some("boolean".into()),
            Shape::Enum(values) => Some(
                values
                    .iter()
                    .map(|value| format!("\"{value}\""))
                    .collect::<Vec<_>>()
                    .join("|"),
            ),
            Shape::List(_) => Some("array".into()),
            Shape::Object(_) => Some("object".into()),
            Shape::Components([only]) => Some(only.to_string()),
            Shape::Any | Shape::Scalar | Shape::Components(_) | Shape::Union => None,
        }
    }
}

/// Whether a name is a built-in call: a function such as `@Count`, an action
/// step such as `@ToAssistant`, or `Action`.
pub(crate) fn is_builtin(name: &str) -> bool {
    matches!(
        name,
        "Count"
            | "First"
            | "Last"
            | "Sum"
            | "Avg"
            | "Min"
            | "Max"
            | "Sort"
            | "Filter"
            | "Round"
            | "Abs"
            | "Floor"
            | "Ceil"
            | "Each"
            | "Run"
            | "ToAssistant"
            | "OpenUrl"
            | "Set"
            | "Reset"
            | "Action"
    )
}

/// `Query` and `Mutation`: calls that only a whole statement may make.
pub(crate) fn is_reserved(name: &str) -> bool {
    matches!(name, "Query" | "Mutation")
}
