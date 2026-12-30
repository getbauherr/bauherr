//! The readiness checklist of a Product: the facts the checks read, the daily refresh, the Tickets opened for
//! gaps and the Tickets that wait for checks that never started. The checks themselves are
//! `bauherr_core::readiness`.

pub mod last_check;
pub mod load;
pub mod not_started;
pub mod refresh;
pub mod release_facts;
pub mod suggest;
pub mod ticket;
pub mod tickets;
pub mod view;
pub mod workflow;

pub use last_check::{LastCheck, load_last_check, save_last_check};
pub use load::{FactsFilter, Loaded, load_facts};
pub use not_started::{NotStarted, NotStartedCause, NotStartedFilter, load_not_started};
pub use refresh::{Refresh, Refreshed, ReleaseStateRefresh, refresh_readiness};
pub use release_facts::{read_release_facts, refresh_release_facts};
pub use suggest::{save_risk_suggestions, save_suggestions, suggest_risk_areas};
pub use ticket::{ReadinessError, open_readiness_ticket};
pub use tickets::{OpenTicket, Opened, open_ticket_of, opened_tickets, product_of_record};
pub use view::{
    ReadinessItem, ReadinessView, ReleaseState, find_finding, readiness, release_state_of,
};
