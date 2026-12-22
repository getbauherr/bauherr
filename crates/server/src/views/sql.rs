//! SQL fragments the views share. Each is a macro that expands to a string literal, so statements are
//! assembled with `concat!` and stay `&'static str`. Records are aliased `r`, runs `s`, Products `p`.

/// `r` is live: somebody waits on it or it is parked.
macro_rules! live_sql {
    () => {
        "(r.waiting_on <> 'nobody' OR r.parked IS NOT NULL)"
    };
}

/// The live run of `r`, joined as `s`.
macro_rules! live_run_sql {
    () => {
        "s.record_id = r.id AND s.status IN ('queued', 'claimed')"
    };
}

/// The terminal events as a list of text literals.
macro_rules! terminal_list {
    () => {
        "'result.accepted', 'production.approved', 'ticket.closed', 'ticket.done-elsewhere', 'intake.closed', \
         'brief.discarded'"
    };
}

/// The terminal events that mean the work was done.
#[allow(unused_macros)]
macro_rules! accepted_list {
    () => {
        "'result.accepted', 'production.approved', 'ticket.done-elsewhere'"
    };
}

/// The events that count a ticket as done in the time and cost figures.
macro_rules! accepting_list {
    () => {
        "'result.accepted', 'ticket.done-elsewhere'"
    };
}

/// The stage-moving events plus the two Brief moves, as a list of text literals.
macro_rules! move_list {
    () => {
        "'intake.accepted', 'brief.approved', 'build.submitted', 'verify.passed', 'verify.overridden', \
         'verify.changes', 'result.sent-back', 'result.accepted', 'production.approved', 'ticket.closed', \
         'ticket.done-elsewhere', 'intake.closed', 'brief.discarded', 'brief.submitted', \
         'brief.changes-requested'"
    };
}

/// Maps an event type to the stage it enters: `FROM events e LEFT JOIN <this> ON m.type = e.type`.
macro_rules! entry_table {
    () => {
        "(VALUES ('intake.accepted'::text, 'brief'::text), ('brief.approved', 'build'), \
         ('build.submitted', 'verify'), ('verify.passed', 'ship'), ('verify.overridden', 'ship'), \
         ('verify.changes', 'build'), ('result.sent-back', 'build'), ('result.accepted', 'done'), \
         ('production.approved', 'done'), ('ticket.closed', 'done'), ('ticket.done-elsewhere', 'done'), \
         ('intake.closed', 'done'), ('brief.discarded', 'done')) AS m(type, stage)"
    };
}

/// The card of `r` is a question the factory is stuck on.
#[allow(unused_macros)]
macro_rules! stuck_sql {
    () => {
        "coalesce(r.card->>'card' = 'question' \
         AND r.card->>'reason' IN ('failed-runs', 'verify-rounds', 'reporter-silent'), false)"
    };
}

/// `r` belongs to the Workspace in `$workspace` and, when `$product` is not null, to that Product.
macro_rules! scope_sql {
    ($workspace:literal, $product:literal) => {
        concat!(
            "r.workspace_id = ",
            $workspace,
            " AND (",
            $product,
            "::bigint IS NULL OR r.product_id = ",
            $product,
            ")"
        )
    };
}

/// The instant `$interval` before the timestamp in `$now`; `$interval` is a literal such as `'168 hours'`.
macro_rules! ago_sql {
    ($now:literal, $interval:literal) => {
        concat!($now, "::timestamptz - interval '", $interval, "'")
    };
}

/// The run `s` is queued, its Product is worked by sessions, and no session of its role was seen in the last
/// ten minutes before `$now`.
macro_rules! no_session_sql {
    ($now:literal) => {
        concat!(
            "coalesce(s.status = 'queued' AND p.executor = 'session' \
             AND NOT EXISTS (SELECT 1 FROM agent_sessions a WHERE a.workspace_id = s.workspace_id \
             AND a.role = s.role AND a.disconnected_at IS NULL \
             AND a.last_seen_at >= ",
            $crate::views::sql::ago_sql!($now, "10 minutes"),
            "), false)"
        )
    };
}

/// The `planStep` of the last step of the live run `s` that names one.
macro_rules! plan_step_sql {
    () => {
        "(SELECT (x.e ->> 'planStep')::bigint \
         FROM jsonb_array_elements(s.steps) WITH ORDINALITY AS x(e, n) \
         WHERE x.e -> 'planStep' IS NOT NULL ORDER BY x.n DESC LIMIT 1)"
    };
}

/// Milliseconds since the claimed run `s` last gave a sign of life.
macro_rules! silent_sql {
    ($now:literal) => {
        concat!(
            "CASE WHEN s.status = 'claimed' \
             THEN (extract(epoch FROM ",
            $now,
            "::timestamptz - s.updated_at) * 1000)::bigint END"
        )
    };
}

#[allow(unused_imports)]
pub(crate) use {
    accepted_list, accepting_list, ago_sql, entry_table, live_run_sql, live_sql, move_list,
    no_session_sql, plan_step_sql, scope_sql, silent_sql, stuck_sql, terminal_list,
};

#[cfg(test)]
mod tests {
    use bauherr_core::views::stages::{
        ACCEPTED_EVENTS, ACCEPTING_EVENTS, MOVE_TYPES, STAGE_ENTRY_EVENTS, TERMINAL_EVENTS,
        stage_entry,
    };
    use bauherr_core::views::status::STUCK_REASONS;

    fn literals(list: &str) -> Vec<&str> {
        list.split(',')
            .map(|word| word.trim().trim_matches('\''))
            .collect()
    }

    fn words(events: &[bauherr_core::events::EventType]) -> Vec<&'static str> {
        events.iter().map(|event| event.as_str()).collect()
    }

    #[test]
    fn the_event_lists_are_the_core_constants() {
        assert_eq!(literals(terminal_list!()), words(&TERMINAL_EVENTS));
        assert_eq!(literals(accepted_list!()), words(&ACCEPTED_EVENTS));
        assert_eq!(literals(accepting_list!()), words(&ACCEPTING_EVENTS));
        assert_eq!(literals(move_list!()), words(&MOVE_TYPES));
    }

    #[test]
    fn the_entry_table_and_stuck_reasons_are_the_core_constants() {
        for event in STAGE_ENTRY_EVENTS {
            let stage = stage_entry(event).unwrap();
            assert!(
                entry_table!().contains(&format!("'{}', '{stage}'", event.as_str()))
                    || entry_table!()
                        .contains(&format!("'{}'::text, '{stage}'::text", event.as_str())),
                "{event:?}"
            );
        }
        assert_eq!(
            entry_table!().matches("('").count(),
            STAGE_ENTRY_EVENTS.len()
        );
        for reason in STUCK_REASONS {
            assert!(stuck_sql!().contains(&format!("'{reason}'")), "{reason}");
        }
    }
}
