use thiserror::Error;

/// The field of a forge issue a relation type is mirrored in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeField {
    BlockedBy,
    Parent,
}

/// Whether the ticket holding the forge field is the edge's `from` or its `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketIs {
    From,
    To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgeLink {
    pub field: ForgeField,
    pub ticket_is: TicketIs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationType {
    pub key: &'static str,
    pub forward: &'static str,
    pub inverse: &'static str,
    pub directed: bool,
    pub blocks_work: bool,
    pub loops_allowed: bool,
    pub single_parent: bool,
    pub forge: Option<ForgeLink>,
}

pub const RELATION_TYPES: [RelationType; 3] = [
    RelationType {
        key: "blocks",
        forward: "blocks",
        inverse: "is blocked by",
        directed: true,
        blocks_work: true,
        loops_allowed: false,
        single_parent: false,
        forge: Some(ForgeLink {
            field: ForgeField::BlockedBy,
            ticket_is: TicketIs::To,
        }),
    },
    RelationType {
        key: "part-of",
        forward: "is part of",
        inverse: "has part",
        directed: true,
        blocks_work: false,
        loops_allowed: false,
        single_parent: true,
        forge: Some(ForgeLink {
            field: ForgeField::Parent,
            ticket_is: TicketIs::From,
        }),
    },
    RelationType {
        key: "relates-to",
        forward: "relates to",
        inverse: "relates to",
        directed: false,
        blocks_work: false,
        loops_allowed: true,
        single_parent: false,
        forge: None,
    },
];

/// An edge the rules refuse, with the sentence the person sees.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct RelationRefused(pub String);

pub fn type_of<'a>(
    key: &str,
    types: &'a [RelationType],
) -> Result<&'a RelationType, RelationRefused> {
    types.iter().find(|entry| entry.key == key).ok_or_else(|| {
        let keys: Vec<&str> = types.iter().map(|entry| entry.key).collect();
        RelationRefused(format!(
            "Unknown relation type \"{key}\": use one of {}.",
            keys.join(", ")
        ))
    })
}

/// The keys of the types whose edges hold work back.
pub fn blocking_keys(types: &[RelationType]) -> Vec<&'static str> {
    types
        .iter()
        .filter(|entry| entry.blocks_work)
        .map(|entry| entry.key)
        .collect()
}
