//! The starter item types (SPEC.md §4.1). A type suggests fields and their
//! order; it never restricts what an item may hold.

use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
pub struct Template {
    pub name: &'static str,
    pub label: &'static str,
    /// What the list shows under the title.
    pub summary: &'static str,
    pub fields: &'static [TemplateField],
}

#[derive(Clone, Copy, Serialize)]
pub struct TemplateField {
    pub name: &'static str,
    pub label: &'static str,
    /// `text`, `secret`, `date`, `int` or `url`.
    pub kind: &'static str,
    /// Several lines of text.
    pub long: bool,
}

const fn field(name: &'static str, label: &'static str, kind: &'static str) -> TemplateField {
    TemplateField { name, label, kind, long: false }
}

const NOTES: TemplateField = TemplateField { name: "notes", label: "Notes", kind: "text", long: true };

pub const TEMPLATES: &[Template] = &[
    Template {
        name: "policy",
        label: "Policy or renewal",
        summary: "provider",
        fields: &[
            field("title", "Title", "text"),
            field("provider", "Provider", "text"),
            field("number", "Policy number", "text"),
            field("covers", "What it covers", "text"),
            field("start", "Start date", "date"),
            field("renewal", "Renewal date", "date"),
            field("premium", "Premium", "text"),
            field("phone", "Contact number", "text"),
            NOTES,
        ],
    },
    Template {
        name: "login",
        label: "Login",
        summary: "username",
        fields: &[
            field("title", "Title", "text"),
            field("url", "Web address", "url"),
            field("username", "Username", "text"),
            field("password", "Password", "secret"),
            NOTES,
        ],
    },
    Template {
        name: "identity",
        label: "Identity document",
        summary: "holder",
        fields: &[
            field("title", "Title", "text"),
            field("holder", "Whose it is", "text"),
            field("number", "Number", "text"),
            field("issued", "Issued", "date"),
            field("expires", "Expires", "date"),
            NOTES,
        ],
    },
    Template {
        name: "note",
        label: "Note",
        summary: "notes",
        fields: &[field("title", "Title", "text"), NOTES],
    },
];

pub fn template(item_type: Option<&str>) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| Some(t.name) == item_type)
}

/// Date fields that count down to something the household must act on,
/// whatever type of item they are on.
pub const DUE_FIELDS: &[&str] = &["renewal", "expires", "due"];
