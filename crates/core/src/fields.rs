//! Fields: one description for everything the panel asks the owner for, a module's settings and the
//! inputs of a control alike. The panel draws its forms from these and knows no module by name, and the
//! core checks every value against the same description.

use crate::modules::size_mb;
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    /// A whole number, or one with decimals when the step has them.
    Number,
    /// "true" or "false".
    Switch,
    /// One of the options.
    Choice,
    /// Memory, such as "4G" or "1536M".
    Size,
    /// Never shown again once it is set.
    Secret,
    /// One or more players who are online, by UUID, joined by commas.
    Players,
    /// A running server, by the UUID of its instance.
    Instance,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub help: Option<String>,
    pub kind: Kind,
    /// What counts while nothing is set.
    pub default: Option<String>,
    /// It cannot stay empty.
    pub required: bool,
    /// The bounds of a number, or of a size in MB.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// How finely a number may be set; whole numbers without one.
    pub step: Option<f64>,
    pub options: Vec<String>,
}

impl Field {
    pub fn new(name: &str, label: &str, kind: Kind) -> Field {
        Field {
            name: name.into(),
            label: label.into(),
            help: None,
            kind,
            default: None,
            required: false,
            min: None,
            max: None,
            step: None,
            options: vec![],
        }
    }

    pub fn help(mut self, help: &str) -> Field {
        self.help = Some(help.into());
        self
    }

    pub fn default(mut self, value: impl ToString) -> Field {
        self.default = Some(value.to_string());
        self
    }

    pub fn required(mut self) -> Field {
        self.required = true;
        self
    }

    pub fn range(mut self, min: f64, max: f64) -> Field {
        (self.min, self.max) = (Some(min), Some(max));
        self
    }

    pub fn step(mut self, step: f64) -> Field {
        self.step = Some(step);
        self
    }

    /// The value in its normal form, or what is wrong with it. An empty value is no value, which only a
    /// required field refuses.
    pub fn check(&self, value: &str) -> Result<String, String> {
        let v = value.trim();
        let wrong = |why: String| Err(format!("{}: {why}", self.label));
        if v.is_empty() {
            return if self.required {
                wrong("it cannot stay empty".into())
            } else {
                Ok(String::new())
            };
        }
        // Values end up on one line of a configuration file.
        if v.len() > 4096 || v.chars().any(char::is_control) {
            return wrong("use one line of at most 4096 characters".into());
        }
        let bounds = |n: f64| match (self.min, self.max) {
            (Some(min), Some(max)) if n < min || n > max => Some(format!("from {min} to {max}")),
            (Some(min), None) if n < min => Some(format!("{min} or more")),
            (None, Some(max)) if n > max => Some(format!("{max} or less")),
            _ => None,
        };
        match self.kind {
            Kind::Text | Kind::Secret => Ok(v.to_string()),
            Kind::Number => {
                let whole = self.step.is_none_or(|s| s.fract() == 0.0);
                match v.parse::<f64>() {
                    Ok(n) if !n.is_finite() || whole && n.fract() != 0.0 => wrong("use a whole number".into()),
                    Ok(n) => match bounds(n) {
                        Some(range) => wrong(format!("use a number {range}")),
                        None => Ok(n.to_string()),
                    },
                    Err(_) => wrong(
                        if whole {
                            "use a whole number"
                        } else {
                            "use a number, such as 1.5"
                        }
                        .into(),
                    ),
                }
            }
            Kind::Switch if v == "true" || v == "false" => Ok(v.to_string()),
            Kind::Switch => wrong("it is either true or false".into()),
            Kind::Choice if self.options.iter().any(|o| o == v) => Ok(v.to_string()),
            Kind::Choice => wrong(format!("choose one of {}", self.options.join(", "))),
            Kind::Size => match size_mb(v) {
                Some(mb) => match bounds(mb as f64) {
                    Some(range) => wrong(format!("use a size {range} MB")),
                    None if mb % 1024 == 0 => Ok(format!("{}G", mb / 1024)),
                    None => Ok(format!("{mb}M")),
                },
                None => wrong("write a size such as 4G or 1536M".into()),
            },
            Kind::Players if v.split(',').all(|p| p.parse::<Uuid>().is_ok()) => Ok(v.to_string()),
            Kind::Players => wrong("choose players who are online".into()),
            Kind::Instance if v.parse::<Uuid>().is_ok() => Ok(v.to_string()),
            Kind::Instance => wrong("choose a running server".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_checked_and_put_in_normal_form() {
        let slots = Field::new("slots", "Player limit", Kind::Number)
            .range(1.0, 1000.0)
            .required();
        let cores = Field::new("cpus", "Core limit", Kind::Number)
            .range(0.1, 64.0)
            .step(0.1);
        let memory = Field::new("memory", "Memory", Kind::Size).range(256.0, 1e6);
        let mut difficulty = Field::new("DIFFICULTY", "Difficulty", Kind::Choice);
        difficulty.options = vec!["easy".into(), "hard".into()];
        let allowlist = Field::new("ALLOWLIST", "Allowlist", Kind::Switch);
        let motd = Field::new("MOTD", "Greeting", Kind::Text);
        let good = [
            (&slots, " 32 ", "32"),
            (&cores, "1.50", "1.5"),
            (&cores, "2", "2"),
            (&cores, "", ""),
            (&memory, "2048", "2G"),
            (&memory, "1536m", "1536M"),
            (&difficulty, "hard", "hard"),
            (&allowlist, "true", "true"),
            (&motd, "Hi: \"all\"", "Hi: \"all\""),
        ];
        for (f, v, want) in good {
            assert_eq!(f.check(v).as_deref(), Ok(want), "{} {v:?}", f.name);
        }
        let bad = [
            (&slots, "", "cannot stay empty"),
            (&slots, "0", "from 1 to 1000"),
            (&slots, "2.5", "whole number"),
            (&slots, "NaN", "whole number"),
            (&slots, "many", "whole number"),
            (&cores, "two", "such as 1.5"),
            (&memory, "100M", "from 256"),
            (&memory, "lots", "such as 4G"),
            (&difficulty, "medium", "easy, hard"),
            (&allowlist, "yes", "true or false"),
            (&motd, "one\ntwo", "one line"),
        ];
        for (f, v, want) in bad {
            let e = f.check(v).unwrap_err();
            assert!(e.contains(want), "{} {v:?}: {want:?} not in {e:?}", f.name);
        }
    }
}
