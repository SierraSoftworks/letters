//! What the services and their models are called.

/// The families of models that sign with a name of their own, each with how their ids tell them.
const FAMILIES: [(&str, &str); 18] = [
    ("claude", "Claude"),
    ("gpt", "GPT"),
    ("gemini", "Gemini"),
    ("gemma", "Gemma"),
    ("qwen", "Qwen"),
    ("llama", "Llama"),
    ("deepseek", "DeepSeek"),
    ("magistral", "Mistral"),
    ("ministral", "Mistral"),
    ("mixtral", "Mistral"),
    ("mistral", "Mistral"),
    ("grok", "Grok"),
    ("glm", "GLM"),
    ("kimi", "Kimi"),
    ("granite", "Granite"),
    ("nemotron", "Nemotron"),
    ("olmo", "OLMo"),
    ("phi", "Phi"),
];

/// What a model of no known family is called.
const OTHER: &str = "AI";

/// Every name [`called`] gives, some more than once.
pub const NAMES: [&str; FAMILIES.len() + 1] = {
    let mut names = [OTHER; FAMILIES.len() + 1];
    let mut at = 0;
    while at < FAMILIES.len() {
        names[at] = FAMILIES[at].1;
        at += 1;
    }
    names
};

/// The name the model of this id goes by, on its cards and under what it wrote.
pub fn called(model: &str) -> &'static str {
    // What stands before the last slash says whose it is, as in `anthropic/claude-sonnet-5.6`.
    let model = model.rsplit('/').next().unwrap_or(model).to_ascii_lowercase();
    // A family stands at the start of a word: `phi` is not told by `dolphin`.
    let starts = |at: &usize| !model[..*at].ends_with(|before: char| before.is_ascii_alphanumeric());
    let find = |tells: &str| model.match_indices(tells).map(|(at, _)| at).find(starts);
    // The one named first counts: a model that was taught by another carries both names.
    let known = FAMILIES.iter().filter_map(|(tells, name)| Some((find(tells)?, *name)));
    known.min_by_key(|(at, _)| *at).map_or(OTHER, |(_, name)| name)
}

/// A service the author may choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Provider {
    #[default]
    Anthropic,
    OpenRouter,
    OpenAi,
    /// LM Studio on this computer.
    LmStudio,
    /// Whatever answers at an address that the author gives.
    Other,
}

impl Provider {
    pub const ALL: [Self; 5] = [Self::Anthropic, Self::OpenRouter, Self::OpenAi, Self::LmStudio, Self::Other];

    /// What a person calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Claude",
            Self::OpenRouter => "OpenRouter",
            Self::OpenAi => "OpenAI",
            Self::LmStudio => "LM Studio",
            Self::Other => "Other",
        }
    }

    /// What settings and addresses call it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenRouter => "openrouter",
            Self::OpenAi => "openai",
            Self::LmStudio => "lmstudio",
            Self::Other => "other",
        }
    }

    /// The service that settings and addresses call `id`.
    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.id() == id)
    }

    /// Where it answers, if that is always the same place.
    pub fn address(self) -> Option<&'static str> {
        match self {
            Self::Anthropic => Some("https://api.anthropic.com"),
            Self::OpenRouter => Some("https://openrouter.ai/api"),
            Self::OpenAi => Some("https://api.openai.com"),
            Self::LmStudio => Some("http://localhost:1234"),
            Self::Other => None,
        }
    }

    /// Whether its models are the author's own to run, on this computer or in a place they gave. There is no
    /// account then, and no telling what a model can do before it is tried.
    pub fn near(self) -> bool {
        matches!(self, Self::LmStudio | Self::Other)
    }

    /// The class of its models of which the most recent is asked when the author picked none, and the name
    /// those go by. `None` where any of them may be the one: it is then picked on connecting.
    pub fn usual(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Anthropic | Self::OpenRouter => Some(("Sonnet", "Claude")),
            Self::OpenAi => Some(("Sol", "GPT")),
            Self::LmStudio | Self::Other => None,
        }
    }

    /// The class that answers soonest, in the same way, where the service is known to have one.
    pub fn quick(self) -> Option<(&'static str, &'static str)> {
        matches!(self, Self::Anthropic | Self::OpenRouter).then_some(("Haiku", "Claude"))
    }
}
