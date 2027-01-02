//! AST of a view. No logic: renderers own state and execution.

#[derive(Debug, Clone, PartialEq)]
pub struct Placeholder {
    pub id: String,
    pub field: Option<String>,
    /// Written `{x!}` / `{x.f!}` (views 1.1): the value skips the leading-dash rule (F6).
    pub raw: bool,
}

impl Placeholder {
    /// `x` or `x.f`, without braces and without the raw mark.
    pub fn name(&self) -> String {
        match &self.field {
            Some(f) => format!("{}.{}", self.id, f),
            None => self.id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Lit(String),
    Ph(Placeholder),
}

/// One argv element (after quote removal), possibly with placeholders.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub parts: Vec<Part>,
    /// Text after quote removal, before placeholder scanning.
    pub text: String,
    pub quoted: bool,
    pub line: usize,
    pub col: usize,
}

impl Word {
    pub fn literal(&self) -> Option<String> {
        let mut s = String::new();
        for p in &self.parts {
            match p {
                Part::Lit(l) => s.push_str(l),
                Part::Ph(_) => return None,
            }
        }
        Some(s)
    }
    pub fn placeholders(&self) -> impl Iterator<Item = &Placeholder> {
        self.parts.iter().filter_map(|p| match p {
            Part::Ph(p) => Some(p),
            _ => None,
        })
    }
}

/// A command as argv. Never passed to a shell.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub argv: Vec<Word>,
}

impl Command {
    /// The same words, wherever they stand in the file (`==` is for two places that are the same).
    pub fn same(&self, other: &Command) -> bool {
        self.argv.iter().map(|w| &w.parts).eq(other.argv.iter().map(|w| &w.parts))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Lines,
    Json,
    /// Field separator; `None` = runs of whitespace (`ws`). Default is tab.
    Sep(Option<String>),
    Cols(Vec<String>),
    Skip(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub cmd: Command,
    pub stages: Vec<Stage>,
    /// Refresh period in seconds (`every`); `None` = run once (log: streamed).
    pub every: Option<u64>,
}

impl Source {
    /// Declared field names; `None` when open (json without `cols`).
    pub fn fields(&self) -> Option<Vec<String>> {
        for s in &self.stages {
            if let Stage::Cols(c) = s {
                return Some(c.clone());
            }
        }
        if self.stages.iter().any(|s| matches!(s, Stage::Json)) {
            None
        } else {
            Some(vec!["line".into()])
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub cmd: Command,
    /// Done as root, by the broker (D07.9); `confirm` is set with it.
    pub root: bool,
    pub confirm: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Table,
    List,
    Form,
    Field,
    Button,
    Toggle,
    Slider,
    Chart,
    Log,
    Image,
}

impl Kind {
    pub fn from_kw(s: &str) -> Option<Kind> {
        Some(match s {
            "text" => Kind::Text,
            "table" => Kind::Table,
            "list" => Kind::List,
            "form" => Kind::Form,
            "field" => Kind::Field,
            "button" => Kind::Button,
            "toggle" => Kind::Toggle,
            "slider" => Kind::Slider,
            "chart" => Kind::Chart,
            "log" => Kind::Log,
            "image" => Kind::Image,
            _ => return None,
        })
    }
    pub fn kw(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Table => "table",
            Kind::List => "list",
            Kind::Form => "form",
            Kind::Field => "field",
            Kind::Button => "button",
            Kind::Toggle => "toggle",
            Kind::Slider => "slider",
            Kind::Chart => "chart",
            Kind::Log => "log",
            Kind::Image => "image",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    pub kind: Kind,
    pub id: Option<String>,
    pub id_pos: (usize, usize),
    pub label: Option<String>,
    /// slider min/max
    pub range: Option<(i64, i64)>,
    pub source: Option<Source>,
    pub action: Option<Action>,
    /// For `field`: id of the owning `form`.
    pub form: Option<String>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub title: String,
    pub widgets: Vec<Widget>,
}

impl View {
    /// Kind of the widget with this id, if any.
    pub fn kind_of(&self, id: &str) -> Option<Kind> {
        self.widgets.iter().find(|w| w.id.as_deref() == Some(id)).map(|w| w.kind)
    }
}
