//! Writes the documentation of the blueprints of a crate.
//!
//! `#[blueprint]` only sees one type. To also use the docs of the views and of their setters, this
//! reads the source files of the crate.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;

use super::blueprint::{
    BlueprintAttributes, Consumer, Setter, Target, Variable, field_wrapper, is_option_type,
    local_ident, looks_inferred, wrapped_view,
};
use super::resolvable::parse_field;

/// How many structs to describe inside of each other.
const MAX_DEPTH: usize = 4;

pub fn document_blueprints(input: TokenStream) -> TokenStream {
    // Some tools, such as rust-analyzer, do not give the location of the source.
    let sources = Span::call_site()
        .unwrap()
        .local_file()
        .map(|path| source_files(&path))
        .unwrap_or_default();
    expand(input, &Sources::parse(&sources)).unwrap_or_else(syn::Error::into_compile_error)
}

fn expand(input: TokenStream, sources: &Sources) -> syn::Result<TokenStream> {
    let parser = Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
    let modules = syn::parse::Parser::parse2(parser, input)?;
    let writer = Writer {
        sources,
        has_links: !modules.is_empty(),
    };

    let mut pages = Pages::default();
    for (file, item) in sources.items() {
        writer.add_item(file, item, &mut pages);
    }

    let imports = modules.iter();
    let groups = pages.0.iter().map(|(group, pages)| {
        let name = syn::Ident::new(group.module(), Span::call_site());
        let docs = group.docs();
        let pages = pages.iter().map(|(name, Page { docs, .. })| {
            let name = local_ident(name, Span::call_site());
            quote! {
                #[doc = #docs]
                #[allow(non_snake_case, non_camel_case_types)]
                pub mod #name {}
            }
        });
        quote! {
            #[doc = #docs]
            pub mod #name { #(#pages)* }
        }
    });
    Ok(quote! {
        // For the links in the docs.
        #(#[allow(unused_imports)] use #imports::*;)*
        #(#groups)*
    })
}

/// A kind of name in a config.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Views,
    Wrappers,
    Functions,
}

impl Group {
    fn module(self) -> &'static str {
        match self {
            Self::Views => "views",
            Self::Wrappers => "wrappers",
            Self::Functions => "functions",
        }
    }

    fn docs(self) -> &'static str {
        match self {
            Self::Views => {
                "Views, such as `TextView: {content: Hello}`.\n\n\
                 Every view also accepts the key `with`, a list of wrappers."
            }
            Self::Wrappers => {
                "Wrappers, for the `with` list of a view.\n\n\
                 ```yaml\nTextView:\n  content: Hello\n  with:\n    - full_width\n    - name: text\n```"
            }
            Self::Functions => {
                "Functions, such as `$concat: [Hello, $name]`.\n\n\
                 The name in a config starts with `$`. In the names of these pages, `_` replaces `.`."
            }
        }
    }
}

struct Page {
    /// The name in a config, such as `Dialog.info`.
    config_name: String,
    docs: String,
}

/// The pages, by the name of their module.
#[derive(Default)]
struct Pages(BTreeMap<Group, BTreeMap<String, Page>>);

impl Pages {
    fn add(&mut self, group: Group, config_name: &str, docs: String) {
        let mut name = config_name.replace(|c: char| !c.is_alphanumeric() && c != '_', "_");
        if name.starts_with(char::is_numeric) {
            name.insert(0, '_');
        }
        let is_keyword = matches!(&*name, "self" | "super" | "crate");
        if !is_keyword && syn::parse_str::<syn::Ident>(&format!("r#{name}")).is_err() {
            return;
        }

        let pages = self.0.entry(group).or_default();
        // Other names can have the same module name, such as `a.b` and `a_b`.
        while pages
            .get(&name)
            .is_some_and(|page| page.config_name != config_name)
        {
            name.push('_');
        }
        // Several definitions can have the same name, with different `cfg` attributes.
        pages.entry(name).or_insert_with(|| Page {
            config_name: config_name.to_string(),
            docs,
        });
    }
}

/// Reads the source files of the crate that contains this file.
fn source_files(path: &Path) -> Vec<(PathBuf, String)> {
    let mut paths = Vec::new();
    match crate_dir(path) {
        Some(dir) => find_files(&dir, &mut paths),
        None => paths.push(path.to_path_buf()),
    }
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            Some((path, text))
        })
        .collect()
}

/// Returns the directory with the source of a crate, or `None` if the crate is a single file.
fn crate_dir(path: &Path) -> Option<PathBuf> {
    let package = path
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("Cargo.toml").exists())?;
    let inside = path.strip_prefix(package).ok()?;
    for targets in ["src/bin", "examples", "tests", "benches"] {
        // Each file, and each directory, is a crate.
        if let Ok(target) = inside.strip_prefix(targets) {
            let dir = package.join(targets).join(target.iter().next()?);
            return (dir != path).then_some(dir);
        }
    }
    inside.starts_with("src").then(|| package.join("src"))
}

fn find_files(dir: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Each file in `src/bin` is a crate.
            if !path.ends_with("src/bin") {
                find_files(&path, paths);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            paths.push(path);
        }
    }
}

/// The parsed files that can contain a part of the docs.
struct Sources {
    files: Vec<Vec<syn::Item>>,
}

impl Sources {
    fn parse(files: &[(PathBuf, String)]) -> Self {
        let tests: Vec<_> = files
            .iter()
            .flat_map(|(path, text)| test_modules(path, text))
            .collect();
        let is_test = |path: &Path| {
            let module = path.with_extension("");
            tests.iter().any(|test| module.starts_with(test))
        };
        // To parse a file is slow, so ignore the ones without any blueprint, config type or view.
        let (main, others): (Vec<_>, Vec<_>) = files
            .iter()
            .filter(|(path, _)| !is_test(path))
            .map(|(_, text)| &**text)
            .partition(|text| text.contains("blueprint") || text.contains("Resolvable"));
        let mut result = Self {
            files: main.into_iter().filter_map(parse_items).collect(),
        };
        let views = result.views();
        let others = others.into_iter().filter(|text| defines_any(text, &views));
        result.files.extend(others.filter_map(parse_items));
        result
    }

    /// Returns the names of the views that the blueprints build.
    fn views(&self) -> BTreeSet<String> {
        let attributes = self.items().filter_map(|(_, item)| {
            let tokens = blueprint_attribute(attributes(item))?;
            syn::parse2::<BlueprintAttributes>(tokens.clone()).ok()
        });
        attributes
            .filter_map(|attributes| Some(Constructor::find(&attributes.base)?.view))
            .collect()
    }

    /// Returns all items, with the index of their file.
    fn items(&self) -> impl Iterator<Item = (usize, &syn::Item)> {
        let files = self.files.iter().enumerate();
        files.flat_map(|(index, file)| file.iter().map(move |item| (index, item)))
    }

    /// Returns all items, starting with the ones of `file`.
    fn items_from(&self, file: usize) -> impl Iterator<Item = (usize, &syn::Item)> {
        let (inside, outside): (Vec<_>, Vec<_>) =
            self.items().partition(|(index, _)| *index == file);
        inside.into_iter().chain(outside)
    }

    /// Finds a type, and returns its docs.
    fn find_type(&self, file: usize, name: &str) -> Option<PublicItem> {
        self.items_from(file).find_map(|(_, item)| {
            let (ident, attrs, vis) = match item {
                syn::Item::Struct(item) => (&item.ident, &item.attrs, &item.vis),
                syn::Item::Enum(item) => (&item.ident, &item.attrs, &item.vis),
                syn::Item::Type(item) => (&item.ident, &item.attrs, &item.vis),
                _ => return None,
            };
            // `#[blueprint]` removes its type.
            let is_match = ident == name && blueprint_attribute(attrs).is_none();
            is_match.then(|| PublicItem::new(attrs, vis))
        })
    }

    /// Finds a method in an inherent implementation, and returns its docs.
    fn find_method(&self, file: usize, view: &str, method: &str) -> Option<PublicItem> {
        self.items_from(file).find_map(|(_, item)| {
            let syn::Item::Impl(item) = item else {
                return None;
            };
            if item.trait_.is_some() || type_name(&item.self_ty)? != view {
                return None;
            }
            item.items.iter().find_map(|item| match item {
                syn::ImplItem::Fn(function) if function.sig.ident == method => {
                    Some(PublicItem::new(&function.attrs, &function.vis))
                }
                _ => None,
            })
        })
    }

    /// Finds the implementation of `Resolvable` for a type.
    fn find_config_type(&self, file: usize, name: &str) -> Option<ConfigType<'_>> {
        self.items_from(file).find_map(|(file, item)| match item {
            syn::Item::Impl(item) => {
                let (path, _) = item.trait_.as_ref()?;
                let is_match = path.segments.last()?.ident == "Resolvable"
                    && type_name(&item.self_ty)? == name;
                is_match.then(|| ConfigType::Manual(docs(&item.attrs)))
            }
            syn::Item::Struct(item) if item.ident == name && derives_resolvable(&item.attrs) => {
                Some(ConfigType::Derived {
                    file,
                    fields: &item.fields,
                })
            }
            _ => None,
        })
    }
}

/// Returns the items of a file, without the tests.
fn parse_items(text: &str) -> Option<Vec<syn::Item>> {
    let mut items = Vec::new();
    flatten(syn::parse_file(text).ok()?.items, &mut items);
    Some(items)
}

/// Checks if a file can contain one of these types, or its methods.
fn defines_any(text: &str, types: &BTreeSet<String>) -> bool {
    text.lines().any(|line| {
        let mut words = line.split(|c: char| !c.is_alphanumeric() && c != '_');
        words.any(|word| matches!(word, "struct" | "enum" | "type" | "impl"))
            && words.any(|word| types.contains(word))
    })
}

/// How a type implements `Resolvable`.
enum ConfigType<'a> {
    /// Contains the docs of the implementation.
    Manual(String),
    Derived { file: usize, fields: &'a syn::Fields },
}

struct PublicItem {
    docs: String,
    is_public: bool,
}

impl PublicItem {
    fn new(attrs: &[syn::Attribute], vis: &syn::Visibility) -> Self {
        Self {
            docs: docs(attrs),
            is_public: matches!(vis, syn::Visibility::Public(_)),
        }
    }
}

/// Returns the paths, without extension, of the test modules that a file declares.
///
/// This searches in the text, because to parse all files is slow.
fn test_modules(path: &Path, text: &str) -> Vec<PathBuf> {
    let is_root = ["lib.rs", "main.rs", "mod.rs"]
        .iter()
        .any(|name| path.ends_with(name));
    let dir = match path.parent() {
        Some(parent) if is_root => parent.to_path_buf(),
        _ => path.with_extension(""),
    };
    text.split("#[cfg(")
        .skip(1)
        .filter_map(|rest| {
            let (condition, rest) = rest.split_once(")]")?;
            if !needs_test(&syn::parse_str(condition).ok()?) {
                return None;
            }
            let (module, _) = rest.split_once(';')?;
            let module: syn::ItemMod = syn::parse_str(&format!("{module};")).ok()?;
            let name = module.ident.unraw().to_string();
            Some(dir.join(name))
        })
        .collect()
}

/// Moves the items of the inline modules to `result`, without the tests.
fn flatten(items: Vec<syn::Item>, result: &mut Vec<syn::Item>) {
    for item in items {
        match item {
            item if is_test(attributes(&item)) => (),
            syn::Item::Mod(module) => {
                flatten(module.content.map(|(_, items)| items).unwrap_or_default(), result);
            }
            item => result.push(item),
        }
    }
}

fn is_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args()
                .is_ok_and(|condition| needs_test(&condition))
    })
}

/// Checks if a `cfg` condition is only true in tests, such as `test` or `all(test, unix)`.
fn needs_test(condition: &syn::Meta) -> bool {
    match condition {
        syn::Meta::Path(path) => path.is_ident("test"),
        syn::Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
            .is_ok_and(|conditions| conditions.iter().any(needs_test)),
        _ => false,
    }
}

/// Returns the attributes of an item that the docs can use.
fn attributes(item: &syn::Item) -> &[syn::Attribute] {
    match item {
        syn::Item::Enum(item) => &item.attrs,
        syn::Item::Impl(item) => &item.attrs,
        syn::Item::Macro(item) => &item.attrs,
        syn::Item::Mod(item) => &item.attrs,
        syn::Item::Struct(item) => &item.attrs,
        syn::Item::Type(item) => &item.attrs,
        _ => &[],
    }
}

/// Returns the arguments of `#[blueprint(...)]`, if any.
fn blueprint_attribute(attrs: &[syn::Attribute]) -> Option<&TokenStream> {
    attrs.iter().find_map(|attr| match &attr.meta {
        syn::Meta::List(list) if list.path.segments.last()?.ident == "blueprint" => {
            Some(&list.tokens)
        }
        _ => None,
    })
}

fn derives_resolvable(attrs: &[syn::Attribute]) -> bool {
    let parser = Punctuated::<syn::Path, syn::Token![,]>::parse_terminated;
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("derive"))
        .filter_map(|attr| attr.parse_args_with(parser).ok())
        .flatten()
        .any(|path| path.segments.last().is_some_and(|name| name.ident == "Resolvable"))
}

/// Returns the last name in the path of a type, such as `Panel` for `crate::views::Panel<V>`.
fn type_name(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => Some(path.path.segments.last()?.ident.unraw().to_string()),
        _ => None,
    }
}

/// Returns the type in the angle brackets, such as `T` for `Vec<T>`.
fn item_type(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(path) = ty else {
        return None;
    };
    let syn::PathArguments::AngleBracketed(arguments) = &path.path.segments.last()?.arguments
    else {
        return None;
    };
    match arguments.args.first()? {
        syn::GenericArgument::Type(ty) => Some(ty),
        _ => None,
    }
}

/// Returns the doc comment. The links become plain text, because they use the scope of the item.
fn docs(attrs: &[syn::Attribute]) -> String {
    let lines: Vec<_> = attrs
        .iter()
        .filter_map(|attr| match &attr.meta {
            syn::Meta::NameValue(syn::MetaNameValue {
                path,
                value:
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(text),
                        ..
                    }),
                ..
            }) if path.is_ident("doc") => Some(text.value()),
            _ => None,
        })
        .collect();
    let lines = lines
        .iter()
        .flat_map(|text| text.split('\n'))
        .map(|line| line.strip_prefix(' ').unwrap_or(line));
    remove_links(&lines.collect::<Vec<_>>().join("\n"))
}

/// Replaces `[text]` and `[text](target)` with `text`. This keeps code and links to websites.
fn remove_links(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(['`', '[']) {
        result.push_str(&rest[..start]);
        rest = &rest[start..];

        if rest.starts_with('`') {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let (fence, code) = rest.split_at(ticks);
            // Without an end, the backtick is a normal character.
            let end = code.find(fence).map_or(ticks, |end| end + 2 * ticks);
            result.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }

        let Some(end) = closing_bracket(rest) else {
            break;
        };
        let (label, after) = (&rest[1..end], &rest[end + 1..]);
        if let Some(target) = after.strip_prefix(": ")
            && (result.is_empty() || result.ends_with('\n'))
        {
            // `[label]: target` defines the target of a link.
            let (target, after) = target.split_once('\n').unwrap_or((target, ""));
            if !target.trim().contains(' ') {
                rest = after;
                continue;
            }
        }
        let target = after
            .strip_prefix('(')
            .and_then(|target| target.split_once(')'))
            .or_else(|| after.strip_prefix('[').and_then(|target| target.split_once(']')));
        match target {
            Some((target, after)) if target.starts_with("http") => {
                result.push_str(&rest[..rest.len() - after.len()]);
                rest = after;
            }
            Some((_, after)) => {
                result.push_str(label);
                rest = after;
            }
            None => {
                result.push_str(label);
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

/// Returns the position of the `]` for the `[` at the start of the text.
fn closing_bracket(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (position, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' if depth == 1 => return Some(position),
            ']' => depth -= 1,
            _ => (),
        }
    }
    None
}

/// Returns the first paragraph, in one line.
fn first_paragraph(docs: &str) -> String {
    let lines: Vec<_> = docs
        .lines()
        .map(str::trim)
        .take_while(|line| !line.is_empty() && !line.starts_with("```"))
        .collect();
    lines.join(" ")
}

/// Adds a sentence. Without a simple paragraph at the end, this starts a new paragraph.
fn add_sentence(docs: &str, separator: &str, sentence: &str) -> String {
    let is_block = |line: &str| {
        line.starts_with(['*', '-', '+', '#', '|', '>', '`', '~'])
            || line.starts_with(|c: char| c.is_ascii_digit())
    };
    let is_paragraph = |line: &str| !line.is_empty() && !is_block(line);
    if docs.is_empty() {
        sentence.to_string()
    } else if docs.lines().map(str::trim).all(is_paragraph) {
        format!("{docs}{separator}{sentence}")
    } else {
        format!("{docs}\n\n{sentence}")
    }
}

/// Adds spaces to all lines, except the first one.
fn indent(text: &str) -> String {
    text.replace('\n', "\n  ")
}

/// Describes the config of the types that the user does not define.
fn known_type(name: &str) -> Option<&'static str> {
    Some(match name {
        "BoxedView" => "a view.",
        "String" => "a text.",
        "StyledString" => {
            "a text, a variable with a `StyledString`, or a function such as `$cursup`."
        }
        "bool" => "`true` or `false`.",
        "f32" | "f64" => "a number.",
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" => "a whole number, 0 or more.",
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" => "a whole number.",
        "Vec2" => "`[x, y]`, `{x: 1, y: 2}` or `zero`.",
        _ => return None,
    })
}

/// Returns a short text for a default value, such as `Vertical` for `Orientation::Vertical`.
fn default_value(default: &syn::Expr) -> String {
    match default {
        syn::Expr::Path(syn::ExprPath { path, .. }) => path.segments.last().to_token_stream(),
        default => default.to_token_stream(),
    }
    .to_string()
}

/// The function that builds a view, such as `Panel::new`.
struct Constructor {
    view: String,
    function: String,
}

impl Constructor {
    fn find(base: &syn::Expr) -> Option<Self> {
        match base {
            // `ScrollView::new(view).scroll_x(true)`
            syn::Expr::MethodCall(call) => Self::find(&call.receiver),
            syn::Expr::Call(call) => {
                let syn::Expr::Path(path) = &*call.func else {
                    return None;
                };
                let mut segments = path.path.segments.iter().rev();
                let function = segments.next()?.ident.to_string();
                let view = segments.next()?.ident.to_string();
                view.starts_with(char::is_uppercase)
                    .then_some(Self { view, function })
            }
            _ => None,
        }
    }
}

/// Returns the name of the method that a consumer calls.
fn setter_name(consumer: &Consumer) -> Option<String> {
    match consumer {
        Consumer::Noop => None,
        Consumer::ForEach(inner) | Consumer::Opt(inner) => setter_name(inner),
        Consumer::Setter(Setter::Ident(name)) => Some(name.to_string()),
        Consumer::Setter(Setter::Call(call)) => match &*call.func {
            syn::Expr::Path(path) => path.path.get_ident().map(ToString::to_string),
            _ => None,
        },
    }
}

/// The parts of the description of a key.
struct Key<'a> {
    /// The key, or `None` for the entire config.
    name: Option<&'a str>,
    ty: &'a syn::Type,
    default: Option<&'a syn::Expr>,
    is_config: bool,
    about: String,
}

struct Writer<'a> {
    sources: &'a Sources,
    /// Whether the views are in the scope of the docs.
    has_links: bool,
}

impl Writer<'_> {
    fn add_item(&self, file: usize, item: &syn::Item, pages: &mut Pages) {
        let result = match item {
            syn::Item::Struct(syn::ItemStruct { attrs, .. })
            | syn::Item::Enum(syn::ItemEnum { attrs, .. }) => match blueprint_attribute(attrs) {
                Some(attributes) => self.add_blueprint(file, attributes, item, attrs, pages),
                None => Ok(()),
            },
            syn::Item::Macro(item) => add_macro(&item.mac, pages),
            _ => Ok(()),
        };
        // The macro of the blueprint reports its errors.
        drop(result);
    }

    fn add_blueprint(
        &self,
        file: usize,
        attributes: &TokenStream,
        item: &syn::Item,
        attrs: &[syn::Attribute],
        pages: &mut Pages,
    ) -> syn::Result<()> {
        let mut attributes: BlueprintAttributes = syn::parse2(attributes.clone())?;
        let about = docs(attrs);

        let text = self.describe(file, &attributes, item, &about)?;
        let group = match attributes.target {
            Target::View => Group::Views,
            Target::Wrapper { .. } => Group::Wrappers,
        };
        pages.add(group, &attributes.name.unraw().to_string(), text);

        if let syn::Item::Struct(item_struct) = item
            && let Some(name) = field_wrapper(&item_struct.fields)?
        {
            attributes.target = Target::Wrapper {
                view: wrapped_view(Span::call_site()),
            };
            let text = self.describe(file, &attributes, item, &about)?;
            pages.add(Group::Wrappers, &name.unraw().to_string(), text);
        }
        Ok(())
    }

    /// Returns the page of a blueprint. `about` replaces the docs of the view.
    fn describe(
        &self,
        file: usize,
        attributes: &BlueprintAttributes,
        item: &syn::Item,
        about: &str,
    ) -> syn::Result<String> {
        let is_wrapper = matches!(attributes.target, Target::Wrapper { .. });
        let constructor = Constructor::find(&attributes.base);
        let constructor = constructor.as_ref();

        let mut text = if about.is_empty() {
            constructor
                .and_then(|constructor| self.summary(file, constructor, is_wrapper))
                .unwrap_or_default()
        } else {
            about.to_string()
        };
        if let Some(Constructor { view, .. }) = constructor {
            let found = self.sources.find_type(file, view);
            let link = match found {
                Some(found) if found.is_public && self.has_links => {
                    format!("[`{view}`](super::{view})")
                }
                _ => format!("`{view}`"),
            };
            text += &format!("\n\nView: {link}");
        }
        text += "\n\n# Config\n\n";

        let view = constructor.map(|constructor| &*constructor.view);
        text += &match item {
            syn::Item::Struct(item) => {
                self.describe_form(file, &item.fields, &item.ident, attributes, view)?
            }
            syn::Item::Enum(item) => {
                let forms = item.variants.iter().map(|variant| {
                    self.describe_form(file, &variant.fields, &variant.ident, attributes, view)
                });
                forms.collect::<syn::Result<Vec<_>>>()?.join("\nOr:\n\n")
            }
            _ => String::new(),
        };
        Ok(text)
    }

    fn summary(
        &self,
        file: usize,
        constructor: &Constructor,
        is_wrapper: bool,
    ) -> Option<String> {
        let Constructor { view, function } = constructor;
        let method = is_wrapper
            .then(|| self.sources.find_method(file, view, function))
            .flatten()
            .filter(|method| !method.docs.is_empty());
        let found = method.or_else(|| self.sources.find_type(file, view))?;
        Some(first_paragraph(&found.docs))
    }

    /// Describes the fields of a struct, or of the variant of an enum.
    fn describe_form(
        &self,
        file: usize,
        fields: &syn::Fields,
        name: &syn::Ident,
        attributes: &BlueprintAttributes,
        view: Option<&str>,
    ) -> syn::Result<String> {
        let is_wrapper = matches!(attributes.target, Target::Wrapper { .. });
        let mut text = String::new();
        for field in fields {
            let var = Variable::parse(field, name, attributes)?;
            if var.is_wrapped && is_wrapper {
                continue;
            }
            text += &self.describe_key(
                file,
                &Key {
                    name: var.loader.config_name.as_deref(),
                    ty: &var.loader.ty,
                    default: var.loader.default.as_ref(),
                    is_config: !var.loader.no_config,
                    about: self.describe_setter(file, field, &var, view),
                },
                0,
            );
        }
        if text.is_empty() {
            text += "No keys.\n";
        }
        Ok(text)
    }

    /// Returns the docs of a field, or the ones of its setter.
    fn describe_setter(
        &self,
        file: usize,
        field: &syn::Field,
        var: &Variable,
        view: Option<&str>,
    ) -> String {
        let mut about = docs(&field.attrs);
        let Some((view, setter)) = view.zip(setter_name(&var.consumer)) else {
            return about;
        };
        // `#[callback_helpers]` generates the other ones.
        let setter = setter
            .strip_suffix("_with_cb")
            .or_else(|| setter.strip_suffix("_cb"))
            .unwrap_or(&setter);
        let Some(method) = self.sources.find_method(file, view, setter) else {
            return about;
        };
        if about.is_empty() {
            about = first_paragraph(&method.docs);
            if about.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '`' | ')')) {
                about.push('.');
            }
        }
        if method.is_public && self.has_links {
            let link = format!("See [`{setter}`](super::{view}::{setter}).");
            return add_sentence(&about, " ", &link);
        }
        about
    }

    fn describe_key(&self, file: usize, key: &Key<'_>, depth: usize) -> String {
        // A collection without any value is empty.
        let is_list = key.is_config
            && type_name(key.ty).is_some_and(|name| name == "Vec" || name == "HashMap");
        let presence = match key.default {
            Some(default) => format!("default: `{}`", default_value(default)),
            None if is_list || is_option_type(key.ty).is_some() => "optional".to_string(),
            None => "**required**".to_string(),
        };
        let value = if key.is_config {
            self.describe_type(file, key.ty, depth)
        } else {
            "a variable.".to_string()
        };
        let label = match key.name {
            Some(name) => format!("`{name}` ({presence})"),
            // Some types accept an empty value.
            None if key.default.is_none() && is_option_type(key.ty).is_none() => {
                "The value".to_string()
            }
            None => format!("The value ({presence})"),
        };
        let text = if key.about.is_empty() {
            value
        } else {
            add_sentence(&key.about, "\\\n", &format!("Accepts: {value}"))
        };
        format!("* {label}: {}\n", indent(&text))
    }

    /// Describes the config for a type.
    fn describe_type(&self, file: usize, ty: &syn::Type, depth: usize) -> String {
        if looks_inferred(ty) {
            return "a callback, from a variable or a function.".to_string();
        }
        let name = type_name(ty).unwrap_or_default();
        if let "Option" | "Box" | "Arc" = &*name
            && let Some(ty) = item_type(ty)
        {
            return self.describe_type(file, ty, depth);
        }
        if name == "Vec"
            && let Some(ty) = item_type(ty)
        {
            return format!("a list. Each item is {}", self.describe_type(file, ty, depth));
        }
        match self.sources.find_config_type(file, &name) {
            Some(ConfigType::Manual(docs)) if !docs.is_empty() => return docs,
            Some(ConfigType::Derived { file, fields }) if depth < MAX_DEPTH => {
                let keys = fields.iter().filter_map(|field| {
                    let loader = parse_field(field).ok()?;
                    let key = Key {
                        name: loader.config_name.as_deref(),
                        ty: &loader.ty,
                        default: loader.default.as_ref(),
                        is_config: !loader.no_config,
                        about: docs(&field.attrs),
                    };
                    Some(self.describe_key(file, &key, depth + 1))
                });
                let keys: String = keys.collect();
                return format!("an object with these keys:\n{}", keys.trim_end());
            }
            _ => (),
        }
        match known_type(&name) {
            Some(text) => text.to_string(),
            None if name.is_empty() => "a value.".to_string(),
            None => format!("`{name}`."),
        }
    }
}

/// Adds the page for a `manual_blueprint!` or a `fn_blueprint!`.
fn add_macro(mac: &syn::Macro, pages: &mut Pages) -> syn::Result<()> {
    let is_function = match mac.path.segments.last() {
        Some(name) if name.ident == "fn_blueprint" => true,
        Some(name) if name.ident == "manual_blueprint" => false,
        _ => return Ok(()),
    };
    mac.parse_body_with(|input: syn::parse::ParseStream<'_>| {
        let docs = docs(&input.call(syn::Attribute::parse_outer)?);
        let (group, name) = if is_function {
            (Group::Functions, input.parse::<syn::LitStr>()?.value())
        } else {
            let first = input.call(syn::Ident::parse_any)?;
            if first == "with" && input.peek(syn::Ident::peek_any) {
                let name = input.call(syn::Ident::parse_any)?;
                (Group::Wrappers, name.unraw().to_string())
            } else {
                (Group::Views, first.unraw().to_string())
            }
        };
        input.parse::<TokenStream>()?;

        let usage = if is_function {
            format!("\n\nName in a config: `${name}`")
        } else {
            String::new()
        };
        // The compiler can require docs on public items.
        let docs = if docs.is_empty() {
            "No description.".to_string()
        } else {
            docs
        };
        pages.add(group, &name, format!("{docs}{usage}"));
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::{Pages, Sources, Writer, crate_dir, first_paragraph, remove_links, source_files};
    use std::path::{Path, PathBuf};

    /// Returns `group/name: text` for each page of a crate with these files.
    fn pages(files: &[(&str, &str)]) -> Vec<(String, String)> {
        let files: Vec<_> = files
            .iter()
            .map(|(path, text)| (PathBuf::from(path), text.to_string()))
            .collect();
        let sources = Sources::parse(&files);
        let writer = Writer {
            sources: &sources,
            has_links: true,
        };
        let mut pages = Pages::default();
        for (file, item) in sources.items() {
            writer.add_item(file, item, &mut pages);
        }
        let pages = pages.0.into_iter().flat_map(|(group, pages)| {
            pages
                .into_iter()
                .map(move |(name, page)| (format!("{}/{name}", group.module()), page.docs))
        });
        pages.collect()
    }

    fn names(files: &[(&str, &str)]) -> Vec<String> {
        pages(files).into_iter().map(|(name, _)| name).collect()
    }

    const FRAME: &str = r#"
        /// Draws a frame, see [`Border`].
        ///
        /// More details.
        pub struct Frame<T>(T);

        impl<T> Frame<T> {
            /// Sets the title
            pub fn set_title(&mut self, title: String) {}

            /// Sets the side.
            fn set_side(&mut self, side: Side) {}

            /// Sets a callback.
            pub fn set_on_press<F: Fn()>(&mut self, f: F) {}
        }
    "#;

    #[test]
    fn finds_the_docs_in_other_files() {
        let blueprint = r#"
            #[cursive_core::blueprint(Frame::new(view))]
            struct Blueprint {
                #[blueprint(with = "frame")]
                view: BoxedView,
                title: Option<String>,
                side: Side,
                #[blueprint(default = Side::Left)]
                /// The other side.
                other: Side,
                on_press: Option<_>,
                items: Vec<Item>,
            }
        "#;
        let types = r#"
            /// `left` or `right`.
            impl Resolvable for Side {}

            #[derive(Debug, Resolvable)]
            struct Item {
                /// The size.
                #[resolvable(config_name = "width", default = 1)]
                size: usize,
                state: Foreign,
            }
        "#;
        let keys = "\
* `title` (optional): Sets the title. See [`set_title`](super::Frame::set_title).\\
  Accepts: a text.
* `side` (**required**): Sets the side.\\
  Accepts: `left` or `right`.
* `other` (default: `Left`): The other side.\\
  Accepts: `left` or `right`.
* `on_press` (optional): Sets a callback. See [`set_on_press`](super::Frame::set_on_press).\\
  Accepts: a callback, from a variable or a function.
* `items` (optional): a list. Each item is an object with these keys:
  * `width` (default: `1`): The size.\\
    Accepts: a whole number, 0 or more.
  * `state` (**required**): `Foreign`.
";
        let start =
            "Draws a frame, see `Border`.\n\nView: [`Frame`](super::Frame)\n\n# Config\n\n";
        assert_eq!(
            pages(&[
                ("src/blueprints.rs", blueprint),
                ("src/config.rs", types),
                ("src/frame.rs", FRAME),
            ]),
            [
                (
                    "views/Frame".to_string(),
                    format!("{start}* `view` (**required**): a view.\n{keys}")
                ),
                ("wrappers/frame".to_string(), format!("{start}{keys}")),
            ]
        );
    }

    #[test]
    fn describes_each_form_of_an_enum() {
        let blueprint = r#"
            /// The docs of the blueprint.
            #[blueprint(with = "text", Text::new)]
            enum Blueprint {
                Empty,
                Content(Option<String>),
                Object { size: u8 },
            }
        "#;
        let [(name, text)] = &pages(&[("src/lib.rs", blueprint)])[..] else {
            panic!("expected one page");
        };
        assert_eq!(name, "wrappers/text");
        assert_eq!(
            text,
            "The docs of the blueprint.\n\nView: `Text`\n\n# Config\n\n\
             No keys.\n\nOr:\n\n\
             * The value (optional): a text.\n\nOr:\n\n\
             * `size` (**required**): a whole number, 0 or more.\n"
        );
    }

    #[test]
    fn a_long_comment_does_not_mix_with_the_values() {
        let blueprint = r#"
            #[blueprint(Frame::new())]
            struct Blueprint {
                /// The title:
                ///
                /// ```yaml
                /// title: a
                /// ```
                title: String,
            }
        "#;
        let pages = pages(&[("src/lib.rs", &format!("{FRAME}{blueprint}"))]);
        let (_, keys) = pages[0].1.split_once("# Config\n\n").unwrap();
        assert_eq!(
            keys,
            "* `title` (**required**): The title:\n  \n  ```yaml\n  title: a\n  ```\n  \n  \
             See [`set_title`](super::Frame::set_title).\n  \n  Accepts: a text.\n"
        );
    }

    #[test]
    fn a_collection_from_a_variable_is_required() {
        let blueprint = r#"
            #[blueprint(V::new())]
            struct Blueprint {
                a: Vec<u8>,
                b: HashMap<String, u8>,
                #[blueprint(config = false)]
                c: Vec<u8>,
            }
        "#;
        let pages = pages(&[("src/lib.rs", blueprint)]);
        let text = &pages[0].1;
        for key in ["`a` (optional)", "`b` (optional)", "`c` (**required**)"] {
            assert!(text.contains(key), "{key}: {text}");
        }
    }

    #[test]
    fn similar_names_have_their_own_page() {
        let source = r#"
            fn_blueprint!("a.b", f);
            fn_blueprint!("a_b", f);
            fn_blueprint!("1st", f);
            #[cfg(unix)]
            fn_blueprint!("c", f);
            #[cfg(windows)]
            fn_blueprint!("c", f);
        "#;
        assert_eq!(
            names(&[("src/lib.rs", source)]),
            ["functions/_1st", "functions/a_b", "functions/a_b_", "functions/c"]
        );
    }

    #[test]
    fn finds_the_other_macros() {
        let source = r#"
            fn_blueprint!(
                /// Quits.
                "Editor.quit", |config, context| Ok(1));
            fn_blueprint!(NAME, |config, context| Ok(1));
            manual_blueprint!(A, |config, context| Ok(A));
            manual_blueprint!(B from { template() });
            manual_blueprint!(with c, |config, context| Ok(C));
            manual_blueprint!(with, |config, context| Ok(D));
        "#;
        let pages = pages(&[("src/lib.rs", source)]);
        let names: Vec<_> = pages.iter().map(|(name, _)| &**name).collect();
        assert_eq!(
            names,
            [
                "views/A",
                "views/B",
                "views/with",
                "wrappers/c",
                "functions/Editor_quit"
            ]
        );
        assert_eq!(pages[4].1, "Quits.\n\nName in a config: `$Editor.quit`");
    }

    #[test]
    fn ignores_tests_and_invalid_blueprints() {
        let blueprint = |name: &str| {
            format!("#[blueprint(V::new(), name = \"{name}\")] struct B {{ a: u8 }}")
        };
        let lib = format!(
            "{} mod inner {{ {} }} #[cfg(test)] mod tests {{ {} }}
            #[cfg(test)]
            manual_blueprint!(Direct, f);
            #[cfg(all(test, feature = \"a\"))]
            mod inline {{ manual_blueprint!(All, f); }}
            #[cfg(all(unix, test))]
            #[macro_use]
            pub(crate) mod checks;
            #[blueprint(V::new())] struct B {{ #[blueprint(unknown = 1)] a: u8 }}",
            blueprint("A"),
            blueprint("Inner"),
            blueprint("Test"),
        );
        assert_eq!(
            names(&[
                ("src/lib.rs", &lib),
                ("src/checks.rs", &blueprint("Check")),
                ("src/checks/more.rs", &blueprint("More")),
                ("src/checks_all.rs", &blueprint("Other")),
            ]),
            ["views/A", "views/Inner", "views/Other"]
        );
    }

    #[test]
    fn links_become_text() {
        for (text, expected) in [
            ("a [`b`](c) d", "a `b` d"),
            ("[b][c] and [d]", "b and d"),
            ("`[x, y]` or ``[z]``", "`[x, y]` or ``[z]``"),
            ("```yaml\na: [b]\n```\n[c]", "```yaml\na: [b]\n```\nc"),
            ("[a](https://b.c) [d]", "[a](https://b.c) d"),
            ("[[a]](b) [c", "[a] [c"),
            ("an unclosed ` [a]", "an unclosed ` a"),
            ("[a]\n\n[a]: b::C\nd", "a\n\nd"),
            ("[a]: one of these", "a: one of these"),
        ] {
            assert_eq!(remove_links(text), expected, "{text}");
        }
    }

    #[test]
    fn a_summary_is_one_line() {
        assert_eq!(first_paragraph("a\nb\n\nc"), "a b");
        assert_eq!(first_paragraph("a\n```\nb\n```"), "a");
    }

    #[test]
    fn reads_the_files_of_the_crate() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = source_files(&src.join("builder/docs.rs"));
        let has = |name: &str| files.iter().any(|(path, _)| *path == src.join(name));
        assert!(has("lib.rs") && has("builder/docs.rs"));
    }

    #[test]
    fn finds_the_directory_of_a_crate() {
        let package = Path::new(env!("CARGO_MANIFEST_DIR"));
        for (path, expected) in [
            ("src/lib.rs", Some("src")),
            ("src/builder/docs.rs", Some("src")),
            ("src/bin/app.rs", None),
            ("src/bin/app/views/a.rs", Some("src/bin/app")),
            ("examples/app.rs", None),
            ("examples/app/blueprints.rs", Some("examples/app")),
            ("build.rs", None),
        ] {
            let expected = expected.map(|dir| package.join(dir));
            assert_eq!(crate_dir(&package.join(path)), expected, "{path}");
        }
    }
}
