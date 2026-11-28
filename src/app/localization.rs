use slint::SharedString;
use std::sync::atomic::{AtomicBool, Ordering};

static PORTUGUESE: AtomicBool = AtomicBool::new(false);
const PT_BR: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/translations_pt_br.rs"));

pub(super) fn select(language: &str) {
    PORTUGUESE.store(language == "pt-BR", Ordering::Relaxed);
}

fn text(source: &str) -> &str {
    if !PORTUGUESE.load(Ordering::Relaxed) {
        return source;
    }
    PT_BR
        .binary_search_by_key(&source, |(english, _)| *english)
        .map_or(source, |index| PT_BR[index].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_preserves_runtime_values_and_english_fallback() {
        select("pt-BR");
        let translated = template("Delete '{0}'?", &[&"Mundo {0}"]);
        let diagnostic = message("Launch failed: /home/test/world");
        let untranslated = message("Third-party content");
        select("en");

        assert_eq!(translated.as_str(), "Excluir 'Mundo {0}'?");
        assert_eq!(diagnostic.as_str(), "Falha ao iniciar: /home/test/world");
        assert_eq!(untranslated.as_str(), "Third-party content");
        assert_eq!(message("Settings saved.").as_str(), "Settings saved.");
    }
}

pub(super) fn message(source: &str) -> SharedString {
    let translated = text(source);
    if let Some((heading, detail)) = source.split_once(": ") {
        let translated_heading = text(heading);
        if translated == source && translated_heading != heading {
            return format!("{translated_heading}: {detail}").into();
        }
    }
    translated.into()
}

pub(super) fn template(source: &str, args: &[&dyn std::fmt::Display]) -> SharedString {
    let mut result = String::new();
    let mut remaining = text(source);
    while let Some((before, placeholder)) = remaining.split_once('{') {
        result.push_str(before);
        let Some((index, after)) = placeholder.split_once('}') else {
            result.push('{');
            result.push_str(placeholder);
            return result.into();
        };
        if let Some(value) = index
            .parse::<usize>()
            .ok()
            .and_then(|index| args.get(index))
        {
            use std::fmt::Write;
            write!(result, "{value}").unwrap();
        } else {
            result.push('{');
            result.push_str(index);
            result.push('}');
        }
        remaining = after;
    }
    result.push_str(remaining);
    result.into()
}
