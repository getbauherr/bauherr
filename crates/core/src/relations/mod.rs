//! Typed edges between tickets: the types, the rules that refuse an edge, and what blocks or finishes a ticket.

mod derive;
mod rules;
mod types;

pub use derive::{Part, blocker_of, part_finished, parts_unfinished, state_of};
pub use rules::{Edge, Labeller, Presence, check_relation, edge_of, normalised, refused_relations};
pub use types::{
    ForgeField, ForgeLink, RELATION_TYPES, RelationRefused, RelationType, TicketIs, blocking_keys,
    type_of,
};
