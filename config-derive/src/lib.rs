//! `#[derive(ConfigComments)]`: the doc comment of each field of a config struct becomes
//! the comment over its setting in the config file, as Java BentoBox's `@ConfigComment`
//! does. A field whose type derives it too is a table of settings, with comments of its
//! own.
//!
//! The settings are named as serde names them with `rename_all = "kebab-case"`.
//! It has no dependencies, so it reads the struct's tokens itself: a struct with named
//! fields and no generics.

use proc_macro::{Delimiter, TokenStream, TokenTree};

/// The text of a `#[doc = "..."]` attribute's group, if that is what `group` is.
fn doc_of(group: &proc_macro::Group) -> Option<String> {
    let mut tokens = group.stream().into_iter();
    match (tokens.next(), tokens.next(), tokens.next()) {
        (Some(TokenTree::Ident(name)), Some(TokenTree::Punct(eq)), Some(TokenTree::Literal(text))) if name.to_string() == "doc" && eq.as_char() == '=' => {
            let text = text.to_string();
            // A plain string literal: what a `///` comment becomes.
            let inner = text.strip_prefix('"')?.strip_suffix('"')?;
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some(other) => out.push(other),
                        None => {}
                    },
                    c => out.push(c),
                }
            }
            Some(out.strip_prefix(' ').unwrap_or(&out).to_string())
        }
        _ => None,
    }
}

#[proc_macro_derive(ConfigComments)]
pub fn derive_config_comments(input: TokenStream) -> TokenStream {
    let mut tokens = input.into_iter().peekable();
    // Up to `struct Name`.
    let mut name = None;
    while let Some(token) = tokens.next() {
        if matches!(&token, TokenTree::Ident(word) if word.to_string() == "struct") {
            if let Some(TokenTree::Ident(ident)) = tokens.next() {
                name = Some(ident.to_string());
            }
            break;
        }
    }
    let body = tokens.find_map(|token| match token {
        TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => Some(group),
        _ => None,
    });
    let (Some(name), Some(body)) = (name, body) else {
        return "compile_error!(\"ConfigComments is for a struct with named fields\");".parse().unwrap();
    };

    // Each field: its doc lines, its name and its type.
    let mut fields: Vec<(String, String, String)> = Vec::new();
    let mut tokens = body.stream().into_iter().peekable();
    loop {
        let mut docs: Vec<String> = Vec::new();
        // Attributes.
        while matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '#') {
            tokens.next();
            if let Some(TokenTree::Group(group)) = tokens.next()
                && let Some(doc) = doc_of(&group)
            {
                docs.push(doc);
            }
        }
        // Visibility.
        if matches!(tokens.peek(), Some(TokenTree::Ident(word)) if word.to_string() == "pub") {
            tokens.next();
            if matches!(tokens.peek(), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis) {
                tokens.next();
            }
        }
        let Some(TokenTree::Ident(field)) = tokens.next() else { break };
        tokens.next(); // the colon
        // The type: up to a comma that is not inside `<...>`.
        let (mut depth, mut ty) = (0i32, Vec::new());
        for token in tokens.by_ref() {
            if let TokenTree::Punct(p) = &token {
                match p.as_char() {
                    '<' => depth += 1,
                    '>' => depth -= 1,
                    ',' if depth == 0 => break,
                    _ => {}
                }
            }
            ty.push(token);
        }
        let ty = ty.into_iter().collect::<TokenStream>().to_string();
        let field = field.to_string();
        let key = field.strip_prefix("r#").unwrap_or(&field).replace('_', "-");
        fields.push((docs.join("\n"), key, ty));
    }

    let mut calls = String::new();
    for (doc, key, ty) in fields {
        if !doc.trim().is_empty() {
            calls.push_str(&format!("out.push((format!(\"{{prefix}}{key}\"), {doc:?}.to_string()));\n"));
        }
        // Settings of a table: a type without comments of its own adds none.
        calls.push_str(&format!(
            "{{ use ::bentobox_core::config::{{NoComments as _, Nested as _}}; (&&::bentobox_core::config::Probe::<{ty}>::new()).nested(&format!(\"{{prefix}}{key}.\"), out); }}\n"
        ));
    }
    format!(
        "impl ::bentobox_core::config::ConfigComments for {name} {{\n    fn comments(prefix: &str, out: &mut Vec<(String, String)>) {{\n        let _ = (prefix, &out);\n{calls}    }}\n}}"
    )
    .parse()
    .unwrap()
}
