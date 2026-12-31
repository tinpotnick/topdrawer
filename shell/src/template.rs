//! The starter item types (SPEC.md §4.1). A type suggests fields and their
//! order; it never restricts what an item may hold.

use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
pub struct Template {
    pub name: &'static str,
    pub label: &'static str,
    /// What the list shows under the title.
    pub summary: &'static str,
    /// How a date on this type is dealt with when it comes due (SPEC.md
    /// §14.2): `renew` (a policy), `keep` (a subscription) or nothing.
    pub closing: &'static str,
    /// Days before a date that reminding starts, unless the item says.
    pub remind: i64,
    pub fields: &'static [TemplateField],
}

#[derive(Clone, Copy, Serialize)]
pub struct TemplateField {
    pub name: &'static str,
    pub label: &'static str,
    /// `text`, `secret`, `date`, `int`, `url`, `money` for an amount (kept
    /// as tidy text), or `code` for the setup key of verification codes
    /// (kept as a secret).
    pub kind: &'static str,
    /// Several lines of text.
    pub long: bool,
    /// Part of this year's term: replaced when the item is renewed, and
    /// kept under "Previous years" (SPEC.md §14.1).
    pub term: bool,
    /// When not empty, the only values offered, as (value, label).
    pub choices: &'static [(&'static str, &'static str)],
}

const fn field(name: &'static str, label: &'static str, kind: &'static str) -> TemplateField {
    TemplateField { name, label, kind, long: false, term: false, choices: &[] }
}

const fn term(name: &'static str, label: &'static str, kind: &'static str) -> TemplateField {
    TemplateField { name, label, kind, long: false, term: true, choices: &[] }
}

const fn long(name: &'static str, label: &'static str) -> TemplateField {
    TemplateField { name, label, kind: "text", long: true, term: false, choices: &[] }
}

const NOTES: TemplateField = long("notes", "Notes");

/// What the item belongs with, in the household's own words: Insurance,
/// Car, Work (SPEC.md §21). Every type has it.
const CATEGORY: TemplateField = field(crate::cover::CATEGORY, "Category", "text");

/// How long before a date reminding starts. One person wants two months to
/// shop around; another is content with a week.
const REMIND: TemplateField = TemplateField {
    name: "remind",
    label: "Start reminding",
    kind: "int",
    long: false,
    term: false,
    choices: &[
        ("7", "A week before"),
        ("14", "Two weeks before"),
        ("30", "A month before"),
        ("60", "Two months before"),
        ("90", "Three months before"),
        ("180", "Six months before"),
    ],
};

const EVERY: TemplateField = TemplateField {
    name: "every",
    label: "Paid",
    kind: "text",
    long: false,
    term: false,
    choices: &[("month", "Every month"), ("year", "Every year")],
};

pub const DEFAULT_REMIND: i64 = 30;

pub const TEMPLATES: &[Template] = &[
    Template {
        name: "policy",
        label: "Policy or renewal",
        summary: "provider",
        closing: "renew",
        remind: 30,
        fields: &[
            field("title", "Title", "text"),
            CATEGORY,
            term("provider", "Provider", "text"),
            term("number", "Policy number", "text"),
            field("covers", "What it covers", "text"),
            term("start", "Start date", "date"),
            term("renewal", "Renewal date", "date"),
            term("premium", "Premium", "text"),
            term("phone", "Contact number", "text"),
            term("url", "Web address", "url"),
            REMIND,
            NOTES,
        ],
    },
    Template {
        name: "subscription",
        label: "Subscription",
        summary: "cost",
        closing: "keep",
        remind: 14,
        fields: &[
            field("title", "Title", "text"),
            CATEGORY,
            term("cost", "Cost", "money"),
            EVERY,
            term("renewal", "Next renewal or review", "date"),
            field("url", "Web address", "url"),
            long("cancel", "How to cancel"),
            REMIND,
            NOTES,
        ],
    },
    Template {
        name: "login",
        label: "Login",
        summary: "username",
        closing: "",
        remind: DEFAULT_REMIND,
        fields: &[
            field("title", "Title", "text"),
            CATEGORY,
            field("url", "Web address", "url"),
            field("username", "Username", "text"),
            field("password", "Password", "secret"),
            field("otp", "Verification code", "code"),
            NOTES,
        ],
    },
    Template {
        name: "identity",
        label: "Identity document",
        summary: "holder",
        closing: "renew",
        remind: 90,
        fields: &[
            field("title", "Title", "text"),
            CATEGORY,
            field("holder", "Whose it is", "text"),
            term("number", "Number", "text"),
            term("issued", "Issued", "date"),
            term("expires", "Expires", "date"),
            REMIND,
            NOTES,
        ],
    },
    Template {
        name: "note",
        label: "Note",
        summary: "notes",
        closing: "",
        remind: DEFAULT_REMIND,
        fields: &[field("title", "Title", "text"), CATEGORY, NOTES],
    },
];

pub fn template(item_type: Option<&str>) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| Some(t.name) == item_type)
}

/// Date fields that count down to something the household must act on,
/// whatever type of item they are on.
pub const DUE_FIELDS: &[&str] = &["renewal", "expires", "due"];
