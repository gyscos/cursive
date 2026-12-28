//! The views, wrappers and functions for a config.
//!
//! This lists what a config can use. See [`builder`](crate::builder) for how to load a config, and how
//! to define more blueprints.
//!
//! ```yaml
//! Panel:
//!   title: Hello
//!   view:
//!     EditView:
//!       with:
//!         - name: edit
//!         - min_width: 20
//! ```
//!
//! * [`views`] lists the views, such as `Panel` and `EditView`.
//! * [`wrappers`] lists the names for the `with` list of a view, such as `name` and `min_width`.
//! * [`functions`] lists the names that start with `$`, such as `$concat`. An application can also
//!   store variables, which use the same syntax.
//!
//! A variable can replace the value of any key, such as `title: $title`.

crate::document_blueprints!(crate::views);
