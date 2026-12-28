//! Build views from configuration.
//!
//! # Features
//!
//! This module is only active if the `builder` feature is enabled. Otherwise, types will still be
//! exposed, blueprints can be defined, but they will be ignored.
//!
//! # Overview
//!
//! This module lets you build a view from a json-like config object.
//!
//! For example, this yaml could be parsed and used to build a basic TextView:
//!
//! ```yaml
//! TextView:
//!     content: foo
//! ```
//!
//! Or, this slightly larger example could build a LinearLayout, relying on a `left_label`
//! variable that would need to be fed:
//!
//! ```yaml
//! LinearLayout:
//!     orientation: horizontal
//!     children:
//!         - TextView: $left_label
//!         - TextView: Center
//!         - Button:
//!             label: Right
//!             callback: $Cursive.quit
//! ```
//!
//! ## Configs
//!
//! Views are described using a `Config`, which is really just an alias for a `serde_json::Value`.
//! Note that we use the json model here, but you could parse it from JSON, yaml, or almost any
//! language supported by serde.
//!
//! ## Context
//!
//! A `Context` helps building views by providing variables that can be used by configs. They also
//! keep a list of available blueprints.
//!
//! ## Blueprints
//!
//! At the core of the builder system, blueprints define _how_ to build views.
//!
//! A blueprint essentially ties a name to a function `fn(Config, Context) -> Result<impl View>`.
//!
//! They are defined using macros - either manually (`manual_blueprint!`) or declaratively
//! (`#[blueprint]`). When a `Context` is created, they are automatically gathered from all
//! dependencies - so third party crates can define blueprints too.
//!
//! ## Variables
//!
//! A text that starts with `$` is the name of a variable, such as `$left_label`. It is an error if
//! the `Context` does not have this variable. For a text that starts with a literal `$`, write `$$`:
//! `$$5.00` shows `$5.00`.
//!
//! An object with a single key that starts with `$` calls a function, such as
//! `{$concat: ["Hello ", $name]}`.
//!
//! Other keys do not use variables, and `$$` has no special meaning there. The labels in the `buttons`
//! of a `Dialog` are such keys.
//!
//! ## Documentation
//!
//! The `blueprints` module lists all views, wrappers and functions of this crate,
//! with their keys. Use [`document_blueprints!`](crate::document_blueprints) to write the same pages for
//! the blueprints of another crate.
//!
//! ## Resolving things
//!
//! Blueprints will need to parse various types from the config to build their views - strings,
//! integers, callbacks, ...
//!
//! To do this, they will rely on the [`Resolvable`](trait@Resolvable) trait. For a struct, such as an
//! item of a list, use [`#[derive(Resolvable)]`](derive@Resolvable).
//!
//! ## Errors
//!
//! Errors show where the problem is in the config, for example:
//!
//! ```text
//! LinearLayout > children[1] > Button > label: missing value
//! ```
//!
//! In a manual blueprint, use [`Context::resolve_field`] to include the name of the field in errors,
//! and [`check_keys`] to refuse misspelled keys. Declarative blueprints do both.
//!
//! # Examples
//!
//! You can see the [`builder` example][builder.rs] and its [yaml config][config].
//!
//! [builder.rs]: https://github.com/gyscos/cursive/blob/main/cursive/examples/builder.rs
//! [config]: https://github.com/gyscos/cursive/blob/main/cursive/examples/builder.yaml
#![cfg_attr(not(feature = "builder"), allow(unused))]

pub(crate) mod resolvable;

pub use self::resolvable::{NoConfig, Resolvable};
pub use cursive_macros::Resolvable;

use crate::views::BoxedView;

use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use std::any::Any;
use std::fmt;

type MakerTrait<T> = dyn Fn(&Config, &Context) -> Result<T, Error> + Send + Sync;

/// Type of a trait-object that can build.
///
/// Stored as variables.
type Maker<T> = Box<MakerTrait<T>>;

type AnyMaker = Maker<Box<dyn Any>>;

/// Type of a config item.
pub type Config = serde_json::Value;

/// Type of a config object.
pub type Object = serde_json::Map<String, serde_json::Value>;

/// Can build a view from a config.
pub type BareBuilder = fn(&serde_json::Value, &Context) -> Result<BoxedView, Error>;

/// Boxed builder
type BoxedBuilder = Box<dyn Fn(&Config, &Context) -> Result<BoxedView, Error> + Send + Sync>;

/// Can build a wrapper from a config.
pub type BareWrapperBuilder = fn(&serde_json::Value, &Context) -> Result<Wrapper, Error>;

/// Boxed wrapper builder
type BoxedWrapperBuilder =
    Box<dyn Fn(&serde_json::Value, &Context) -> Result<Wrapper, Error> + Send + Sync>;

/// Can wrap a view.
pub type Wrapper = Box<dyn FnOnce(BoxedView) -> BoxedView + Send>;

/// Can build a callback
pub type BareVarBuilder = fn(&serde_json::Value, &Context) -> Result<Box<dyn Any>, Error>;

/// Boxed variable builder
///
/// If you store a variable of this type, when loading type `T`, it will run
/// this builder and try to downcast the result to `T`.
pub type BoxedVarBuilder =
    Arc<dyn Fn(&serde_json::Value, &Context) -> Result<Box<dyn Any>, Error> + Send + Sync>;

/// Everything needed to prepare a view from a config.
///
/// - Current blueprints
/// - Any stored variables/callbacks
///
/// Cheap to clone (uses `Arc` internally).
#[derive(Clone)]
pub struct Context {
    // TODO: Merge variables and blueprints?
    // TODO: Use RefCell? Or even Arc<Mutex>?
    // So we can still modify the context when sub-context are alive.
    variables: Arc<Variables>,
    blueprints: Arc<Blueprints>,
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let vars: Vec<_> = self.variables.keys().collect();
        let blueprints: Vec<_> = self.blueprints.keys().collect();
        let wrappers: Vec<_> = self.blueprints.wrapper_keys().collect();

        write!(f, "Variables: {vars:?}, ")?;
        write!(f, "Blueprints: {blueprints:?}, ")?;
        write!(f, "Wrappers: {wrappers:?}")?;

        Ok(())
    }
}

struct Blueprints {
    blueprints: HashMap<String, BoxedBuilder>,
    wrappers: HashMap<String, BoxedWrapperBuilder>,
    parent: Option<Arc<Blueprints>>,
}

/// Wrapper around a value that makes it Cloneable, but can only be resolved once.
pub struct ResolveOnce<T>(Arc<Mutex<Option<T>>>);

/// Return a variable-maker (for use in store_with)
pub fn resolve_once<T>(value: T) -> impl Fn(&Config, &Context) -> Result<T, Error>
where
    T: Send,
{
    let value = Mutex::new(Some(value));
    move |_, _| {
        value
            .lock()
            .take()
            .ok_or_else(|| Error::MakerFailed("variable was already resolved".to_string()))
    }
}

impl<T> ResolveOnce<T> {
    /// Create a new `ResolveOnce` which will resolve, once, to the given value.
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    /// Take the value from self.
    pub fn take(&self) -> Option<T> {
        self.0.lock().take()
    }

    /// Check if there is a value still to be resolved in self.
    pub fn is_some(&self) -> bool {
        self.0.lock().is_some()
    }
}

impl Blueprints {
    fn wrapper_keys(&self) -> impl Iterator<Item = &String> {
        self.wrappers
            .keys()
            .chain(self.parent.iter().flat_map(|parent| {
                let parent: Box<dyn Iterator<Item = &String>> = Box::new(parent.wrapper_keys());
                parent
            }))
    }

    fn keys(&self) -> impl Iterator<Item = &String> {
        self.blueprints
            .keys()
            .chain(self.parent.iter().flat_map(|parent| {
                let parent: Box<dyn Iterator<Item = &String>> = Box::new(parent.keys());
                parent
            }))
    }

    fn build(&self, name: &str, config: &Config, context: &Context) -> Result<BoxedView, Error> {
        if let Some(blueprint) = self.blueprints.get(name) {
            (blueprint)(config, context)
                .map_err(|e| Error::BlueprintFailed(name.into(), Box::new(e)))
        } else {
            match self.parent {
                Some(ref parent) => parent.build(name, config, context),
                None => Err(Error::BlueprintNotFound(name.into())),
            }
        }
    }

    fn build_wrapper(
        &self,
        name: &str,
        config: &Config,
        context: &Context,
    ) -> Result<Wrapper, Error> {
        if let Some(blueprint) = self.wrappers.get(name) {
            (blueprint)(config, context)
                .map_err(|e| Error::BlueprintFailed(name.into(), Box::new(e)))
        } else {
            match self.parent {
                Some(ref parent) => parent.build_wrapper(name, config, context),
                None => Err(Error::BlueprintNotFound(name.into())),
            }
        }
    }
}

enum VarEntry {
    // Proxy variable used for sub-templates
    Proxy(Arc<String>),

    // Regular variable set by user or blueprint
    //
    // Set by user:
    //  - Clone-able
    //  -
    Maker(AnyMaker),

    // Embedded config by intermediate node
    Config(Config),
    // Optional: store blueprints separately?
}

impl VarEntry {
    fn proxy(var_name: impl Into<String>) -> Self {
        VarEntry::Proxy(Arc::new(var_name.into()))
    }

    fn maker(maker: AnyMaker) -> Self {
        VarEntry::Maker(maker)
    }

    fn config(config: impl Into<Config>) -> Self {
        VarEntry::Config(config.into())
    }
}

/// A scope: some variables, and the scope around them.
///
/// A stored entry can use these variables:
///
/// * A config: the ones of the scope that stores it. For an argument of a template, this is the scope
///   of the user of the template, without the other arguments. It can also use the ones of the scopes
///   inside of this one, except the arguments of templates.
/// * A proxy: the ones of the scopes around the one that stores it.
///
/// For example, in `{Titled: {title: {$concat: ["My ", $title]}}}`, `$title` is not the argument.
struct Variables {
    // Shared with the copies that `rebase` makes.
    variables: Arc<HashMap<String, VarEntry>>,

    kind: ScopeKind,

    // If something is not found in this scope, try the next one!
    parent: Option<Arc<Variables>>,

    // If this is a copy with another parent: the scope that the variables were stored in.
    original: Option<Arc<Variables>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    /// Variables from the application or from a blueprint.
    Plain,

    /// The arguments of a template.
    Arguments,
}

/// Error during config parsing.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The configuration was invalid.
    InvalidConfig {
        /// Description of the issue
        message: String,

        /// Optional offending config object
        config: Config,
    },

    /// Found no variable with the given name.
    NoSuchVariable(String),

    /// Found a variable, but with a different type than expected.
    IncorrectVariableType {
        /// Name of the offending variable
        name: String,
        /// Expected type
        expected_type: String,
    },

    /// Could not load the given config.
    CouldNotLoad {
        /// Expected type
        expected_type: String,

        /// Config value that could not be parsed
        config: Config,
    },

    /// All variants from a multi-variant blueprint failed.
    AllVariantsFailed {
        /// Config value that could not be parsed
        config: Config,
        /// List of errors for the blueprint variants.
        errors: Vec<Error>,
    },

    /// A blueprint was not found
    BlueprintNotFound(String),

    /// A blueprint failed to run.
    ///
    /// This is in direct cause to an error in an actual blueprint.
    BlueprintFailed(String, Box<Error>),

    /// A field of a config object failed.
    FieldFailed {
        /// Name of the field.
        field: String,
        /// What failed in this field.
        error: Box<Error>,
    },

    /// An item of a config array failed.
    ItemFailed {
        /// Index of the item. The first one is 0.
        index: usize,
        /// What failed in this item.
        error: Box<Error>,
    },

    /// A required value is missing.
    MissingValue,

    /// A config object has a key that nothing reads.
    UnknownKey {
        /// The unknown key.
        key: String,
        /// All valid keys.
        expected: Vec<String>,
    },

    /// The config is not a reference to a variable.
    NotAVariable(Config),

    /// A maker failed to produce a value.
    MakerFailed(String),

    /// We failed to resolve a value.
    ///
    /// It means we failed to load it as a variable, and also failed to load it as a config.
    ResolveFailed {
        /// Failure while resolving the value as a variable.
        var_failure: Box<Error>,

        /// Failure while resolving the value as a config.
        config_failure: Box<Error>,
    },
}

impl Error {
    /// Convenient method to create an error from a message and a problematic config.
    pub fn invalid_config<S: Into<String>, C: Clone + Into<Config>>(
        message: S,
        config: &C,
    ) -> Self {
        let message = message.into();
        let config = config.clone().into();
        Error::InvalidConfig { message, config }
    }

    /// Adds the field where this error happened.
    pub fn in_field(self, field: impl Into<String>) -> Self {
        Error::FieldFailed {
            field: field.into(),
            error: Box::new(self),
        }
    }

    /// Adds the index of the array item where this error happened.
    pub fn in_item(self, index: usize) -> Self {
        Error::ItemFailed {
            index,
            error: Box::new(self),
        }
    }

    /// Returns the more useful side of a `ResolveFailed`, or `self` for other errors.
    fn useful_side(&self) -> &Self {
        match self {
            Error::ResolveFailed {
                var_failure,
                config_failure,
            } => match **var_failure {
                Error::NotAVariable(_) => config_failure.useful_side(),
                _ => var_failure.useful_side(),
            },
            error => error,
        }
    }

    fn relevance(&self) -> Relevance {
        match self.useful_side() {
            Error::FieldFailed { error, .. } if matches!(**error, Error::MissingValue) => {
                Relevance::MissingField
            }
            Error::FieldFailed { .. } | Error::ItemFailed { .. } | Error::BlueprintFailed(..) => {
                Relevance::Specific
            }
            // `{$foo: ...}` is a variable, not an object with an unknown key.
            Error::UnknownKey { key, .. } if !key.starts_with('$') => Relevance::Specific,
            Error::AllVariantsFailed { config, errors } => {
                likely_variant(config, errors).map_or(Relevance::General, |likely| likely.relevance)
            }
            _ => Relevance::General,
        }
    }

    /// Writes the error itself, without its location.
    fn fmt_cause(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidConfig { message, config } => {
                write!(f, "{}{}", message.trim_end_matches('.'), Found(config))
            }
            Error::NoSuchVariable(name) => {
                write!(f, "no variable named `{name}`")?;
                if !name.starts_with(|c: char| c.is_alphabetic() || "._".contains(c)) {
                    // This is probably a text, such as `$5.00`.
                    write!(f, " (write `$$` for a text that starts with `$`)")?;
                }
                Ok(())
            }
            Error::IncorrectVariableType {
                name,
                expected_type,
            } => write!(
                f,
                "variable `{name}` is not of type `{}`",
                short_type(expected_type)
            ),
            Error::CouldNotLoad {
                expected_type,
                config,
            } => write!(
                f,
                "expected a variable of type `{}`{}",
                short_type(expected_type),
                Found(config)
            ),
            Error::AllVariantsFailed { config, errors } => {
                write!(f, "no variant matches{}", Found(config))?;
                for (i, error) in errors.iter().enumerate() {
                    write!(f, "{} {error}", if i == 0 { ":" } else { ";" })?;
                }
                Ok(())
            }
            Error::BlueprintNotFound(name) => write!(f, "no blueprint named `{name}`"),
            Error::MissingValue => write!(f, "missing value"),
            Error::UnknownKey { key, expected } => {
                write!(f, "unknown key `{key}`")?;
                if expected.is_empty() {
                    return Ok(());
                }
                write!(f, " (expected: {})", quoted(expected))
            }
            Error::NotAVariable(config) => write!(f, "expected a variable{}", Found(config)),
            Error::MakerFailed(message) => write!(f, "{message}"),
            // These only add a location.
            Error::BlueprintFailed(_, error)
            | Error::FieldFailed { error, .. }
            | Error::ItemFailed { error, .. } => error.fmt_cause(f),
            Error::ResolveFailed { .. } => self.useful_side().fmt_cause(f),
        }
    }
}

/// How likely it is that the user wants the variant with this error.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Relevance {
    /// The error is about the entire config.
    General,
    /// A field is missing. This can also mean that the config is for another variant.
    MissingField,
    /// The error is about one part of the config.
    Specific,
}

struct LikelyVariant<'a> {
    error: &'a Error,
    relevance: Relevance,
}

/// Returns the error of the variant that the user most likely wants, if one is more likely than all
/// others.
fn likely_variant<'a>(config: &Config, errors: &'a [Error]) -> Option<LikelyVariant<'a>> {
    // No variant can use a variable that does not exist.
    if parse_var(config).is_some() {
        return errors
            .iter()
            .find(|error| matches!(error.useful_side(), Error::NoSuchVariable(_)))
            .map(|error| LikelyVariant {
                error,
                relevance: Relevance::Specific,
            });
    }
    if !config.is_object() && !config.is_array() {
        return None;
    }
    let mut variants: Vec<_> = errors
        .iter()
        .map(|error| LikelyVariant {
            error,
            relevance: error.relevance(),
        })
        .collect();
    let best = variants.iter().map(|variant| variant.relevance).max()?;
    variants.retain(|variant| variant.relevance == best);
    if best == Relevance::General || variants.len() > 1 {
        return None;
    }
    variants.pop()
}

/// Shows the location and the cause, such as `LinearLayout > children[1] > Button > label: missing
/// value`.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut error = self;
        let mut separator = "";
        loop {
            error = match error.useful_side() {
                Error::BlueprintFailed(name, error) => {
                    write!(f, "{separator}{name}")?;
                    error
                }
                Error::FieldFailed { field, error } => {
                    write!(f, "{separator}{field}")?;
                    error
                }
                Error::ItemFailed { index, error } => {
                    write!(f, "[{index}]")?;
                    error
                }
                Error::AllVariantsFailed { config, errors } => {
                    let Some(likely) = likely_variant(config, errors) else {
                        break;
                    };
                    error = likely.error;
                    continue;
                }
                _ => break,
            };
            separator = " > ";
        }
        if !separator.is_empty() {
            write!(f, ": ")?;
        }
        error.fmt_cause(f)
    }
}

impl std::error::Error for Error {}

/// Shows the config that caused an error, if there is one.
struct Found<'a>(&'a Config);

impl fmt::Display for Found<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// Longer configs are cut.
        const MAX_CHARS: usize = 80;

        if self.0.is_null() {
            return Ok(());
        }
        let config = self.0.to_string();
        match config.char_indices().nth(MAX_CHARS) {
            None => write!(f, ", found `{config}`"),
            Some((end, _)) => write!(f, ", found `{}...`", &config[..end]),
        }
    }
}

/// Removes the modules and the anonymous lifetimes from the name of a type.
///
/// For example, `alloc::sync::Arc<&'_ str>` becomes `Arc<&str>`.
fn short_type(name: &str) -> String {
    let mut short = String::new();
    for part in name.replace("&'_ ", "&").split("::") {
        // What is left of the last word in `short` is not part of this path.
        let path_start = short
            .rfind(|c: char| !c.is_alphanumeric() && c != '_')
            .map_or(0, |i| i + 1);
        short.truncate(path_start);
        short.push_str(part);
    }
    short
}

/// Formats names as "`a`, `b`".
fn quoted(names: impl IntoIterator<Item: fmt::Display>) -> String {
    let names: Vec<_> = names.into_iter().map(|name| format!("`{name}`")).collect();
    names.join(", ")
}

/// Checks that a config object only has the given keys.
///
/// This prevents that a misspelled key, or a config with the wrong shape, is silently ignored. It
/// accepts a missing (null) config, but no other config that is not an object. Without `keys`, it also
/// accepts `true`, such as in `full_screen: true`.
///
/// The config of a view can also have the key `with`: include it in `keys`.
pub fn check_keys(config: &Config, keys: &[&str]) -> Result<(), Error> {
    if keys.is_empty() && matches!(config, Config::Bool(true)) {
        return Ok(());
    }

    if !config.is_object() && !config.is_null() {
        let message = if keys.is_empty() {
            "Expected no value".to_string()
        } else {
            format!("Expected an object (keys: {})", quoted(keys))
        };
        return Err(Error::invalid_config(message, config));
    }

    let mut found = config.as_object().into_iter().flat_map(Object::keys);
    match found.find(|key| !keys.contains(&key.as_str())) {
        None => Ok(()),
        Some(key) => Err(Error::UnknownKey {
            key: key.clone(),
            expected: keys.iter().map(|key| key.to_string()).collect(),
        }),
    }
}

/// Reads an object with a single name as key.
pub(crate) fn single_entry(object: &Object) -> Result<(&String, &Config), Error> {
    let mut entries = object.iter();
    match (entries.next(), entries.next()) {
        (Some(entry), None) => Ok(entry),
        (None, _) => Err(Error::invalid_config("Expected non-empty object", object)),
        _ => {
            let mut names: Vec<_> = object.keys().collect();
            names.sort();
            Err(Error::InvalidConfig {
                message: format!("Expected a single name, but got {}", quoted(names)),
                config: Config::Null,
            })
        }
    }
}

/// Error caused by an invalid config.
#[derive(Debug)]
pub struct ConfigError {
    /// Variable names present more than once in the config.
    ///
    /// Each variable can only be read once.
    pub duplicate_vars: HashSet<String>,

    /// Variable names not registered in the context before loading the config.
    pub missing_vars: HashSet<String>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let issues = [
            ("missing variables", &self.missing_vars),
            ("variables used more than once", &self.duplicate_vars),
        ];
        let mut separator = "";
        for (issue, names) in issues.into_iter().filter(|(_, names)| !names.is_empty()) {
            let mut names: Vec<_> = names.iter().collect();
            names.sort();
            write!(f, "{separator}{issue}: {}", quoted(names))?;
            separator = "; ";
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

impl ConfigError {
    /// Creates a config error if any issue is detected.
    fn from(duplicate_vars: HashSet<String>, missing_vars: HashSet<String>) -> Result<(), Self> {
        if duplicate_vars.is_empty() && missing_vars.is_empty() {
            Ok(())
        } else {
            Err(Self {
                duplicate_vars,
                missing_vars,
            })
        }
    }
}

// Parse the given config, and yields all the variable names found.
fn inspect_variables<F: FnMut(&str)>(config: &Config, on_var: &mut F) {
    match config {
        Config::String(_) => {
            if let Some(name) = parse_var(config) {
                on_var(name);
            }
        }
        Config::Array(array) => {
            for value in array {
                inspect_variables(value, on_var);
            }
        }
        Config::Object(object) => {
            for value in object.values() {
                inspect_variables(value, on_var);
            }
        }
        _ => (),
    }
}
new_default!(Context);

impl Context {
    /// Prepare a new context using registered blueprints.
    pub fn new() -> Self {
        // Collect a distributed set of blueprints.
        #[cfg(feature = "builder")]
        let blueprints = inventory::iter::<Blueprint>()
            .map(|blueprint| blueprint.as_tuple())
            .collect();

        #[cfg(not(feature = "builder"))]
        let blueprints = Default::default();

        // for (blueprint, _) in &blueprints {
        //     eprintln!("{blueprint:?}");
        // }

        #[cfg(feature = "builder")]
        let wrappers = inventory::iter::<WrapperBlueprint>()
            .map(|blueprint| blueprint.as_tuple())
            .collect();

        #[cfg(not(feature = "builder"))]
        let wrappers = Default::default();

        // Store callback blueprints as variables for now.
        #[cfg(feature = "builder")]
        let variables = inventory::iter::<CallbackBlueprint>()
            .map(|blueprint| blueprint.as_tuple())
            .collect();

        #[cfg(not(feature = "builder"))]
        let variables = Default::default();

        let blueprints = Arc::new(Blueprints {
            blueprints,
            wrappers,
            parent: None,
        });

        let variables = Arc::new(Variables {
            variables: Arc::new(variables),
            kind: ScopeKind::Plain,
            parent: None,
            original: None,
        });

        Self {
            blueprints,
            variables,
        }
    }

    /// Resolve a value.
    ///
    /// Needs to be a reference to a variable.
    pub fn resolve_as_var<T: 'static + Resolvable>(&self, config: &Config) -> Result<T, Error> {
        // Use same strategy as for blueprints: always include a "config", potentially null
        if let Some(name) = parse_var(config) {
            // log::info!("Trying to load variable {name:?}");
            // Option 1: a simple variable name.
            self.load(name, &Config::Null)
        } else if let Some(config) = config.as_object() {
            // Option 2: an object with a key (variable name pointing to a cb
            // blueprint) and a body (config for the blueprint).
            let (key, value) = config
                .iter()
                .next()
                .and_then(|(key, value)| Some((key.strip_prefix('$')?, value)))
                .ok_or_else(|| Error::NotAVariable(config.clone().into()))?;

            self.load(key, value)
                .map_err(|error| error.in_field(format!("${key}")))
        } else {
            // Here we did not find anything that looks like a variable.
            // Let's just bubble up, and hope we can use resolve() instead.
            Err(Error::NotAVariable(config.clone()))
        }
    }

    fn resolve_as_builder<T: Resolvable + 'static>(&self, config: &Config) -> Result<T, Error> {
        // TODO: return a cheap error here, no allocation
        let config = config
            .as_object()
            .ok_or_else(|| Error::invalid_config("Expected string", config))?;

        // Option 2: an object with a key (variable name pointing to a cb
        // blueprint) and a body (config for the blueprint).
        let (key, value) = config.iter().next().ok_or_else(|| Error::InvalidConfig {
            message: "Expected non-empty body".into(),
            config: config.clone().into(),
        })?;

        let key = key.strip_prefix('$').ok_or_else(|| Error::InvalidConfig {
            message: "Expected variable as key".into(),
            config: config.clone().into(),
        })?;

        self.load(key, value)
    }

    /// Resolve a value straight from the config.
    ///
    /// This will not attempt to load the value as a variable if the config is a string.
    ///
    /// Note however that while loading as a config, it may still resolve nested values as
    /// variables.
    pub fn resolve_as_config<T: Resolvable + 'static>(&self, config: &Config) -> Result<T, Error> {
        // First, it could be a variable pointing to a config from a template view
        if let Some(name) = parse_var(config) {
            // Option 1: a simple variable name.
            if let Ok(var) = self.load(name, &Config::Null) {
                return Ok(var);
            }
        }

        if let Ok(value) = self.resolve_as_builder(config) {
            return Ok(value);
        }

        T::from_config(config, self)
    }

    /// Resolve a value
    pub fn resolve<T: Resolvable + 'static>(&self, config: &Config) -> Result<T, Error> {
        let var_failure = Box::new(match self.resolve_as_var(config) {
            Ok(value) => return Ok(value),
            Err(err) => err,
        });

        // Not `resolve_as_config`: it would load the same variable again.
        let config_failure = Box::new(match T::from_config(config, self) {
            Ok(value) => return Ok(value),
            Err(err) => err,
        });

        Err(Error::ResolveFailed {
            var_failure,
            config_failure,
        })
    }

    /// Resolve a field of a config object.
    ///
    /// Like `resolve(&config[field])`, but errors include the name of the field.
    pub fn resolve_field<T: Resolvable + 'static>(
        &self,
        config: &Config,
        field: &str,
    ) -> Result<T, Error> {
        let value = &config[field];
        self.resolve(value).map_err(|error| {
            if !value.is_null() {
                return error.in_field(field);
            }
            if config.is_object() || config.is_null() {
                return Error::MissingValue.in_field(field);
            }
            Error::invalid_config(format!("Expected an object with the key `{field}`"), config)
        })
    }

    /// Resolve a field of a config object, using the given default if it is missing.
    ///
    /// Like `resolve_or(&config[field], if_missing)`, but errors include the name of the field.
    pub fn resolve_field_or<T: Resolvable + 'static>(
        &self,
        config: &Config,
        field: &str,
        if_missing: T,
    ) -> Result<T, Error> {
        Ok(self
            .resolve_field::<Option<T>>(config, field)?
            .unwrap_or(if_missing))
    }

    /// Resolve a value, using the given default if the key is missing.
    pub fn resolve_or<T: Resolvable + 'static>(
        &self,
        config: &Config,
        if_missing: T,
    ) -> Result<T, Error> {
        Ok(self.resolve::<Option<T>>(config)?.unwrap_or(if_missing))
    }

    fn store_entry(&mut self, name: impl Into<String>, entry: VarEntry) {
        // This will fail if there are any sub_context alive.
        // On the other hand, would anyone store variables after the fact?
        let name = name.into();
        let variables = Arc::get_mut(&mut self.variables)
            .and_then(|variables| Arc::get_mut(&mut variables.variables));
        if let Some(variables) = variables {
            variables.insert(name, entry);
        } else {
            log::error!("Context was not available to store variable `{name}`.");
        }
    }

    /// Store a new variable that can only be resolved once.
    pub fn store_once<T>(&mut self, name: impl Into<String>, value: T)
    where
        T: Send + 'static,
    {
        self.store_with(name, resolve_once(value));
    }

    /// Store a new variable maker.
    pub fn store_with<T: 'static>(
        &mut self,
        name: impl Into<String>,
        maker: impl 'static + Fn(&Config, &Context) -> Result<T, Error> + Send + Sync,
    ) {
        let name = name.into();
        // eprintln!(
        //     "Storing {name} with {:?} (for {})",
        //     std::any::TypeId::of::<T>(),
        //     std::any::type_name::<T>()
        // );
        let maker: AnyMaker = Box::new(move |config, context| {
            let res: T = (maker)(config, context)?;
            // eprintln!("Generated type ID: {:?}", res.type_id());
            let b: Box<dyn Any> = Box::new(res);
            // eprintln!("Boxed type ID: {:?}", b.as_ref().type_id());
            Ok(b)
        });

        self.store_entry(name, VarEntry::Maker(maker));
    }

    /// Store a new variable for resolution.
    ///
    /// Can be a callback, a usize, ...
    pub fn store<S, T>(&mut self, name: S, value: T)
    where
        S: Into<String>,
        T: Clone + Send + Sync + 'static,
    {
        self.store_with(name, move |_, _| Ok(value.clone()));
    }

    /// Store a view for resolution.
    ///
    /// The view can be resolved as a `BoxedView`.
    ///
    /// Note that this will only resolve this view _once_.
    ///
    /// If the view should be resolved more than that, consider calling `store_with` and
    /// re-constructing a `BoxedView` (maybe by cloning your view) every time.
    pub fn store_view<S, T>(&mut self, name: S, view: T)
    where
        S: Into<String>,
        T: crate::view::IntoBoxedView,
    {
        self.store_once(name, BoxedView::new(view.into_boxed_view()));
    }

    /// Store a new config.
    ///
    /// The config can use the variables of this context. It cannot use the arguments of a template
    /// that uses this variable.
    pub fn store_config(&mut self, name: impl Into<String>, config: impl Into<Config>) {
        self.store_entry(name, VarEntry::config(config));
    }

    /// Store a new variable proxy.
    pub fn store_proxy(&mut self, name: impl Into<String>, new_name: impl Into<String>) {
        self.store_entry(name, VarEntry::proxy(new_name));
    }

    /// Register a new blueprint _for this context only_.
    pub fn register_blueprint<F>(&mut self, name: impl Into<String>, blueprint: F)
    where
        F: Fn(&Config, &Context) -> Result<BoxedView, Error> + 'static + Send + Sync,
    {
        if let Some(blueprints) = Arc::get_mut(&mut self.blueprints) {
            blueprints
                .blueprints
                .insert(name.into(), Box::new(blueprint));
        }
    }

    /// Register a new wrapper blueprint _for this context only_.
    pub fn register_wrapper_blueprint<F>(&mut self, name: impl Into<String>, blueprint: F)
    where
        F: Fn(&Config, &Context) -> Result<Wrapper, Error> + 'static + Send + Sync,
    {
        if let Some(blueprints) = Arc::get_mut(&mut self.blueprints) {
            blueprints.wrappers.insert(name.into(), Box::new(blueprint));
        }
    }

    /*
    /// Loads a variable of the given type.
    ///
    /// This does not require Resolvable on `T`, but will also not try to deserialize.
    ///
    /// It should be used for types that simply cannot be parsed from config, like closures.
    pub fn load_as_var<T: Any>(
        &self,
        name: &str,
        config: &Config,
    ) -> Result<T, Error> {
        self.variables.call_on_any(
            name,
            self.on_maker(name, config),
            |config| self.resolve_as_var(config),
        )
    }
    */

    // Helper function to implement load_as_var and load
    fn on_maker<T: 'static + Resolvable>(
        &self,
        maker: &AnyMaker,
        name: &str,
        config: &Config,
    ) -> Result<T, Error> {
        let res: Box<dyn Any> = (maker)(config, self)?;

        // eprintln!(
        //     "Trying to load {name} as {:?} (for {})",
        //     std::any::TypeId::of::<T>(),
        //     std::any::type_name::<T>()
        // );
        // eprintln!(
        //     "Loading var `{name}`: found type ID {:?}",
        //     res.as_ref().type_id()
        // );
        T::from_any(res).ok_or_else(|| {
            // It was not the right type :(
            Error::IncorrectVariableType {
                name: name.into(),
                expected_type: std::any::type_name::<T>().into(),
            }
        })
    }

    /// Loads a variable of the given type.
    ///
    /// If a variable with this name is found but is a Config, tries to deserialize it.
    ///
    /// Note: `config` can be `&Config::Null` for loading simple variables.
    pub fn load<T: Resolvable + Any>(&self, name: &str, config: &Config) -> Result<T, Error> {
        let mut name = name.to_string();
        // The variables that a config can use. `scope` is one of its parents.
        let mut variables = Arc::clone(&self.variables);
        let mut scope = Arc::clone(&self.variables);
        loop {
            let Some((holder, entry)) = scope.find(&name) else {
                return Err(Error::NoSuchVariable(name));
            };
            let new_name = match entry {
                // `config` comes from this context, and not from the scope of a proxy. So here, the
                // function also uses the variables of this context.
                VarEntry::Maker(maker) if !config.is_null() => {
                    return self.on_maker(maker, &name, config);
                }
                VarEntry::Maker(maker) => {
                    let scope = Context {
                        blueprints: Arc::clone(&self.blueprints),
                        variables: Arc::clone(&variables),
                    };
                    return scope.on_maker(maker, &name, config);
                }
                VarEntry::Config(value) => {
                    let scope = Context {
                        blueprints: Arc::clone(&self.blueprints),
                        variables: variables.rebase(holder, holder.config_scope()),
                    };
                    return scope.resolve(value);
                }
                VarEntry::Proxy(new_name) => new_name.to_string(),
            };
            let Some(new_scope) = holder.proxy_scope().map(Arc::clone) else {
                return Err(Error::NoSuchVariable(new_name));
            };
            variables = variables.rebase(holder, holder.config_scope());
            name = new_name;
            scope = new_scope;
        }
    }

    /// Build a wrapper with the given config
    pub fn build_wrapper(&self, config: &Config) -> Result<Wrapper, Error> {
        // Expect a single key
        let (key, value) = match config {
            Config::String(key) => (key, &Config::Null),
            Config::Object(config) => single_entry(config)?,
            _ => {
                return Err(Error::InvalidConfig {
                    message: "Expected string or object".into(),
                    config: config.clone(),
                });
            }
        };

        let wrapper = self.blueprints.build_wrapper(key, value, self)?;

        Ok(wrapper)
    }

    /// Validate a config.
    ///
    /// Returns an error if any variable is missing or used more than once.
    pub fn validate(&self, config: &Config) -> Result<(), ConfigError> {
        let mut vars = HashSet::new();

        let mut duplicates = HashSet::new();

        inspect_variables(config, &mut |variable| {
            if !vars.insert(variable.to_string()) {
                // Error! We found a duplicate!
                duplicates.insert(variable.to_string());
            }
        });

        let not_found: HashSet<String> = vars
            .into_iter()
            .filter(|var| !self.variables.variables.contains_key(var))
            .collect();

        ConfigError::from(duplicates, not_found)
    }

    fn get_wrappers(&self, config: &Config) -> Result<Vec<Wrapper>, Error> {
        let with = match config.get("with") {
            None | Some(Config::Null) => return Ok(Vec::new()),
            Some(Config::Array(with)) => with,
            Some(with) => {
                let error = Error::invalid_config("Expected a list of wrappers", with);
                return Err(error.in_field("with"));
            }
        };

        with.iter()
            .enumerate()
            .map(|(i, with)| {
                self.build_wrapper(with)
                    .map_err(|error| error.in_item(i).in_field("with"))
            })
            .collect()
    }

    /// Build a new view from the given config.
    pub fn build(&self, config: &Config) -> Result<BoxedView, Error> {
        let (key, value) = match config {
            // Some views can be built from a null config.
            Config::String(name) => (name, &serde_json::Value::Null),
            // Most view require a full object.
            Config::Object(config) => single_entry(config)?,
            _ => {
                return Err(Error::InvalidConfig {
                    message: "Expected object or string.".into(),
                    config: config.clone(),
                });
            }
        };

        let with = self
            .get_wrappers(value)
            .map_err(|error| Error::BlueprintFailed(key.clone(), Box::new(error)))?;

        let mut view = self.blueprints.build(key, value, self)?;

        // Now, apply optional wrappers
        for wrapper in with {
            view = (wrapper)(view);
        }

        Ok(view)
    }

    /// Prepare a new context with some variable overrides.
    pub fn sub_context<F>(&self, f: F) -> Context
    where
        F: FnOnce(&mut Context),
    {
        self.new_scope(ScopeKind::Plain, f)
    }

    fn new_scope(&self, kind: ScopeKind, f: impl FnOnce(&mut Context)) -> Context {
        let variables = Arc::new(Variables {
            variables: Arc::default(),
            kind,
            parent: Some(Arc::clone(&self.variables)),
            original: None,
        });

        let blueprints = Arc::new(Blueprints {
            blueprints: HashMap::new(),
            wrappers: HashMap::new(),
            parent: Some(Arc::clone(&self.blueprints)),
        });

        let mut context = Context {
            blueprints,
            variables,
        };
        f(&mut context);
        context
    }

    /// Builds a view from a template config.
    ///
    /// `template` should be a config describing a view, potentially using variables.
    /// Any value in `config` will be stored as a variable when rendering the template.
    ///
    /// The variables in `config` are the ones of this context, even if the template has an argument
    /// with the same name.
    ///
    /// A value in `config` can also use the variables that the views of the template add, such as
    /// `{$print: $content}` inside of `$EditView.with_content`. This does not include a value that is
    /// only a variable, such as `$content`. If this context has a variable with the same name, the one
    /// from the view replaces it.
    pub fn build_template(&self, config: &Config, template: &Config) -> Result<BoxedView, Error> {
        let res = self
            .new_scope(ScopeKind::Arguments, |c| {
                let mut store = |name: &str, value: &Config| match parse_var(value) {
                    Some(var) => c.store_proxy(name, var),
                    None => c.store_config(name, value.clone()),
                };
                match config {
                    Config::Object(config) => {
                        config.iter().for_each(|(name, value)| store(name, value));
                    }
                    _ => store(".", config),
                }
            })
            .build(template)?;

        Ok(res)
    }
}

/// Returns the name of a variable, such as `foo` for `$foo`.
///
/// `$$` is a literal `$`, and does not start a variable.
fn parse_var(value: &Config) -> Option<&str> {
    let name = value.as_str()?.strip_prefix('$')?;
    (!name.starts_with('$')).then_some(name)
}

impl Variables {
    fn keys(&self) -> impl Iterator<Item = &String> {
        self.variables
            .keys()
            .chain(self.parent.iter().flat_map(|parent| {
                let parent: Box<dyn Iterator<Item = &String>> = Box::new(parent.keys());
                parent
            }))
    }

    /// Finds a variable in this scope, or in its parents.
    ///
    /// Also returns the scope that has this variable.
    fn find(self: &Arc<Self>, name: &str) -> Option<(&Arc<Self>, &VarEntry)> {
        let mut holder = self;
        loop {
            if let Some(entry) = holder.variables.get(name) {
                return Some((holder, entry));
            }
            holder = holder.parent.as_ref()?;
        }
    }

    /// Returns the scope of the configs that are stored here.
    ///
    /// The user of a template wrote its arguments, so they cannot use the other arguments.
    fn config_scope(self: &Arc<Self>) -> &Arc<Self> {
        match &self.parent {
            Some(parent) if self.kind == ScopeKind::Arguments => parent,
            _ => self.original.as_ref().unwrap_or(self),
        }
    }

    /// Returns the scope of the proxies that are stored here.
    ///
    /// A proxy can have the same name as its target, so it cannot use this scope.
    fn proxy_scope(&self) -> Option<&Arc<Self>> {
        self.original.as_deref().unwrap_or(self).parent.as_ref()
    }

    /// Returns `base`, with the scopes that are between `self` and `holder`.
    ///
    /// `holder` must be `self`, or one of its parents.
    ///
    /// This does not include the arguments of templates. For example, an argument of a template can
    /// use `$content` from an inner `$EditView.with_content`, but not the arguments of an inner
    /// template.
    fn rebase(self: &Arc<Self>, holder: &Arc<Self>, base: &Arc<Self>) -> Arc<Self> {
        let parent = match &self.parent {
            Some(parent) if !Arc::ptr_eq(self, holder) => parent,
            _ => return Arc::clone(base),
        };
        let new_parent = parent.rebase(holder, base);
        if self.kind == ScopeKind::Arguments {
            return new_parent;
        }
        if Arc::ptr_eq(&new_parent, parent) {
            return Arc::clone(self);
        }
        Arc::new(Variables {
            variables: Arc::clone(&self.variables),
            kind: ScopeKind::Plain,
            parent: Some(new_parent),
            original: Some(Arc::clone(self.original.as_ref().unwrap_or(self))),
        })
    }
}

/// Describes how to build a callback.
pub struct CallbackBlueprint {
    /// Name used in config file to use this callback.
    ///
    /// The config file will include an extra $ at the beginning.
    pub name: &'static str,

    /// Function to run this blueprint.
    pub builder: BareVarBuilder,
}

impl CallbackBlueprint {
    fn as_tuple(&self) -> (String, VarEntry) {
        let cb: AnyMaker = Box::new(self.builder);
        (self.name.into(), VarEntry::maker(cb))
    }
}

/// Describes how to build a view.
pub struct Blueprint {
    /// Name used in config file to use this blueprint.
    pub name: &'static str,

    /// Function to run this blueprint.
    pub builder: BareBuilder,
}

impl Blueprint {
    fn as_tuple(&self) -> (String, BoxedBuilder) {
        (self.name.into(), Box::new(self.builder))
    }
}

/// Describes how to build a view wrapper.
pub struct WrapperBlueprint {
    /// Name used in config file to use this wrapper.
    pub name: &'static str,

    /// Function to run this blueprint.
    pub builder: BareWrapperBuilder,
}

impl WrapperBlueprint {
    fn as_tuple(&self) -> (String, BoxedWrapperBuilder) {
        (self.name.into(), Box::new(self.builder))
    }
}

#[cfg(feature = "builder")]
inventory::collect!(Blueprint);
#[cfg(feature = "builder")]
inventory::collect!(CallbackBlueprint);
#[cfg(feature = "builder")]
inventory::collect!(WrapperBlueprint);

#[cfg(not(feature = "builder"))]
#[macro_export]
/// Define a blueprint to build this view from a config file.
macro_rules! manual_blueprint {
    ($(#[$docs:meta])* $name:ident from $config_builder:expr) => {};
    ($(#[$docs:meta])* with $name:ident, $builder:expr) => {};
    ($(#[$docs:meta])* $name:ident, $builder:expr) => {};
}

#[cfg(feature = "builder")]
#[macro_export]
/// Define a blueprint to manually build this view from a config file.
///
/// Note: this is entirely ignored (not even type-checked) if the `builder` feature is not
/// enabled.
///
/// There are 3 variants of this macro:
///
/// * `manual_blueprint!(Identifier, |config, context| make_the_view(...))`
///   This registers the recipe under `Identifier`, and uses the given closure to build
///   the view.
/// * `manual_blueprint!(Identifier from { parse_some_config(...) })`
///   This register under `Identifier` a recipe that forwards the creation to another
///   config using [`Context::build_template`].
/// * `manual_blueprint`(with Identifier, |config, context| Ok(|view| wrap_the_view(view, ...)))`
///   This register a "with" blueprint under `Identifier`, which will prepare a view wrapper.
///
/// Doc comments before the name are for [`document_blueprints!`](crate::document_blueprints).
macro_rules! manual_blueprint {
    // Remember to keep the inactive version above in sync
    ($(#[$docs:meta])* $name:ident from $config_builder:expr) => {
        $crate::submit! {
            $crate::builder::Blueprint {
                name: stringify!($name),
                builder: |config, context| {
                    let template = $config_builder;
                    context.build_template(config, &template)
                },
            }
        }
    };
    ($(#[$docs:meta])* with $name:ident, $builder:expr) => {
        $crate::submit! {
            $crate::builder::WrapperBlueprint {
                name: stringify!($name),
                builder: |config, context| {
                    let builder: fn(&$crate::reexports::serde_json::Value, &$crate::builder::Context) -> Result<_, $crate::builder::Error> = $builder;
                    let wrapper = (builder)(config, context)?;

                    Ok(Box::new(move |view| {
                        let view = (wrapper)(view);
                        $crate::views::BoxedView::boxed(view)
                    }))
                }
            }
        }
    };
    ($(#[$docs:meta])* $name:ident, $builder:expr) => {
        $crate::submit! {
            $crate::builder::Blueprint {
                name: stringify!($name),
                builder: |config, context| {
                    let builder: fn(&$crate::reexports::serde_json::Value, &$crate::builder::Context) -> Result<_,$crate::builder::Error> = $builder;
                    (builder)(config, context).map($crate::views::BoxedView::boxed)
                },
            }
        }
    };
}

#[cfg(not(feature = "builder"))]
#[macro_export]
/// Define a macro for a variable builder.
macro_rules! fn_blueprint {
    ($(#[$docs:meta])+ $name:literal, $builder:expr) => {};
    ($name: expr, $builder:expr) => {};
}

#[cfg(feature = "builder")]
#[macro_export]
/// Define a macro for a variable builder.
///
/// Doc comments before the name are for [`document_blueprints!`](crate::document_blueprints):
///
/// ```rust
/// cursive_core::fn_blueprint!(
///     /// Changes a text to upper case.
///     "shout",
///     |config, context| {
///         let text: String = context.resolve(config)?;
///         Ok(text.to_uppercase())
///     }
/// );
/// # fn main() {}
/// ```
macro_rules! fn_blueprint {
    // Remember to keep the inactive version above in sync
    ($(#[$docs:meta])+ $name:literal, $builder:expr) => {
        $crate::fn_blueprint!($name, $builder);
    };
    ($name: expr, $builder:expr) => {
        $crate::submit! {
            $crate::builder::CallbackBlueprint {
                name: $name,
                builder: |config, context| {
                    let builder: fn(&$crate::reexports::serde_json::Value, &$crate::builder::Context) -> Result<_, $crate::builder::Error> = $builder;
                    Ok(Box::new((builder)(config, context)?))
                },
            }
        }
    };
}

/// Shows another view, such as a variable. This adds a `with` list to a view that is a variable.
#[crate::blueprint(view, name = "View")]
struct ViewBlueprint {
    view: BoxedView,
}

// TODO: A $format blueprint that parses a f-string and renders variables in there.
// Will need to look for various "string-able" types as variables.
// (String mostly, maybe integers)
// Probably needs regex crate to parse the template.

fn_blueprint!(
    /// Joins a list of texts into one text.
    ///
    /// ```yaml
    /// TextView:
    ///   $concat: ["Hello ", $name]
    /// ```
    "concat",
    |config, context| {
        let values = config
            .as_array()
            .ok_or_else(|| Error::invalid_config("Expected array", config))?;

        values
            .iter()
            .enumerate()
            .map(|(i, value)| {
                context
                    .resolve::<String>(value)
                    .map_err(|error| error.in_item(i))
            })
            .collect::<Result<String, _>>()
    }
);

fn_blueprint!(
    /// Reads a text with styles, in the [cursup](crate::utils::markup::cursup) format.
    ///
    /// ```yaml
    /// TextView:
    ///   $cursup: "Press /bold{Enter}"
    /// ```
    "cursup",
    |config, context| {
        let text: String = context.resolve(config)?;

        Ok(crate::utils::markup::cursup::parse(text))
    }
);

#[cfg(feature = "builder")]
#[cfg(test)]
mod tests {

    #[test]
    fn test_load_config() {
        use crate::view::Finder;

        let config = r#"
            LinearLayout:
                children:
                    - TextView:
                        content: $foo
                        with:
                            - name: text
                    - DummyView
                    - TextView: bar
                    - LinearLayout:
                        orientation: horizontal
                        children:
                            - TextView: "Age?"
                            - DummyView
                            - EditView:
                                with:
                                    - name: edit
                with:
                    - full_screen
        "#;

        let foo = "Foo";

        let config: crate::builder::Config = yaml_serde::from_str(config).unwrap();

        let mut context = crate::builder::Context::new();

        // Here we're still missing the $foo variable.
        assert!(context.validate(&config).is_err());

        context.store("foo", foo.to_string());

        // Now everything is find.
        context.validate(&config).unwrap();

        // Build the view from the config
        let mut res = context.build(&config).unwrap();

        // The top-level view should be a full-screen view
        assert!(
            res.downcast_ref::<crate::views::ResizedView<crate::views::BoxedView>>()
                .is_some()
        );

        // The view should be reachable by name
        let content = res
            .call_on_name("text", |v: &mut crate::views::TextView| v.get_content())
            .unwrap();

        assert_eq!(content.source(), foo);
    }
}
