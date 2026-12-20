//! Bilingual (English / Brazilian Portuguese) localization via embedded Fluent catalogs.

use std::fmt;
use std::str::FromStr;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;

const EN_FTL: &str = include_str!("../locales/en/main.ftl");
const PT_BR_FTL: &str = include_str!("../locales/pt-BR/main.ftl");

/// Supported UI and CLI languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Lang {
    /// English (default fallback).
    #[default]
    #[serde(rename = "en")]
    En,
    /// Brazilian Portuguese.
    #[serde(rename = "pt-BR", alias = "pt_BR", alias = "pt")]
    PtBr,
}

impl Lang {
    /// BCP-47 language tag.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::PtBr => "pt-BR",
        }
    }

    /// Detects the preferred language from the OS locale.
    #[must_use]
    pub fn detect_os() -> Self {
        sys_locale::get_locale()
            .as_deref()
            .map(Self::from_tag)
            .unwrap_or(Self::En)
    }

    /// Parses a BCP-47 locale or `Accept-Language` header fragment.
    #[must_use]
    pub fn from_tag(tag: &str) -> Self {
        for part in tag.split(',') {
            let clean = part
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if clean.starts_with("pt") {
                return Self::PtBr;
            }
            if clean.starts_with("en") {
                return Self::En;
            }
        }
        Self::En
    }

    /// Resolves language precedence: CLI override → env var → config → OS locale.
    #[must_use]
    pub fn resolve(cli: Option<Self>, config: Option<Self>) -> Self {
        if let Some(l) = cli {
            return l;
        }
        if let Ok(env_lang) = std::env::var("SKILL_MEISTER_LANG")
            && !env_lang.trim().is_empty()
        {
            return Self::from_tag(&env_lang);
        }
        if let Some(l) = config {
            return l;
        }
        Self::detect_os()
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl FromStr for Lang {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.trim().to_ascii_lowercase();
        if lower.starts_with("pt") {
            Ok(Self::PtBr)
        } else if lower.starts_with("en") {
            Ok(Self::En)
        } else {
            Err(format!(
                "unsupported language '{s}'; expected 'en' or 'pt-BR'"
            ))
        }
    }
}

/// Embedded Fluent translator for a chosen [`Lang`].
pub struct I18n {
    lang: Lang,
    bundle: FluentBundle<FluentResource>,
}

impl fmt::Debug for I18n {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("I18n").field("lang", &self.lang).finish()
    }
}

impl I18n {
    /// Builds a translator from embedded `.ftl` catalogs.
    #[must_use]
    pub fn new(lang: Lang) -> Self {
        let (id, src): (LanguageIdentifier, &str) = match lang {
            Lang::En => ("en".parse().expect("valid langid"), EN_FTL),
            Lang::PtBr => ("pt-BR".parse().expect("valid langid"), PT_BR_FTL),
        };
        let resource =
            FluentResource::try_new(src.to_owned()).expect("embedded FTL catalog must parse");
        let mut bundle = FluentBundle::new(vec![id]);
        bundle.set_use_isolating(false);
        let _ = bundle.add_resource(resource);
        Self { lang, bundle }
    }

    /// Active language.
    #[must_use]
    pub const fn lang(&self) -> Lang {
        self.lang
    }

    /// Formats a message key without arguments, falling back to the key string.
    #[must_use]
    pub fn t(&self, key: &str) -> String {
        self.format(key, None)
    }

    /// Formats a message key with named string/number arguments.
    #[must_use]
    pub fn tf(&self, key: &str, args: &FluentArgs<'_>) -> String {
        self.format(key, Some(args))
    }

    fn format(&self, key: &str, args: Option<&FluentArgs<'_>>) -> String {
        let Some(msg) = self.bundle.get_message(key) else {
            return key.to_owned();
        };
        let Some(pattern) = msg.value() else {
            return key.to_owned();
        };
        let mut errors = Vec::new();
        self.bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_en_and_pt_br_catalogs() {
        let en = I18n::new(Lang::En);
        let pt = I18n::new(Lang::PtBr);
        assert_eq!(en.t("nav-dashboard"), "Overview");
        assert_eq!(pt.t("nav-dashboard"), "Visão geral");
        assert_eq!(Lang::from_tag("pt-BR,pt;q=0.9,en;q=0.8"), Lang::PtBr);
        assert_eq!(Lang::from_tag("en-US,en;q=0.9"), Lang::En);
    }
}
