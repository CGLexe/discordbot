//! Strict custom-ID grammar and buttons for Now Playing controls.

use serenity::all::{ButtonStyle, CreateActionRow, CreateButton};

use crate::error::BotError;

/// Operations exposed by Now Playing buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlOp {
    PauseResume,
    Skip,
    Stop,
    SeekBack,
    SeekForward,
    VolumeUp,
    VolumeDown,
}

impl ControlOp {
    fn code(self) -> &'static str {
        match self {
            Self::PauseResume => "pp",
            Self::Skip => "skip",
            Self::Stop => "stop",
            Self::SeekBack => "sbk",
            Self::SeekForward => "sfw",
            Self::VolumeUp => "vup",
            Self::VolumeDown => "vdn",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        match code {
            "pp" => Some(Self::PauseResume),
            "skip" => Some(Self::Skip),
            "stop" => Some(Self::Stop),
            "sbk" => Some(Self::SeekBack),
            "sfw" => Some(Self::SeekForward),
            "vup" => Some(Self::VolumeUp),
            "vdn" => Some(Self::VolumeDown),
            _ => None,
        }
    }
}

/// Build a custom ID under Discord's 100-character limit.
pub fn control_custom_id(guild_id: u64, generation: u64, op: ControlOp) -> String {
    format!("discordbot:ctrl:{guild_id}:{generation}:{}", op.code())
}

fn parse_canonical_u64(value: &str) -> Result<u64, BotError> {
    if value.is_empty()
        || value.len() > 20
        || !value.bytes().all(|byte| byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(BotError::InvalidComponent(
            "invalid numeric field".to_owned(),
        ));
    }
    value
        .parse::<u64>()
        .map_err(|_| BotError::InvalidComponent("invalid numeric field".to_owned()))
}

/// Parse a control custom ID strictly.
pub fn parse_control_custom_id(raw: &str) -> Result<(u64, u64, ControlOp), BotError> {
    if raw.len() > 100 {
        return Err(BotError::InvalidComponent("custom ID too long".to_owned()));
    }
    let parts = raw.split(':').collect::<Vec<_>>();
    match parts.as_slice() {
        ["discordbot" | "wavemelo", "ctrl", guild_id, generation, op] => {
            let guild_id = parse_canonical_u64(guild_id)?;
            let generation = parse_canonical_u64(generation)?;
            let op = ControlOp::from_code(op)
                .ok_or_else(|| BotError::InvalidComponent("unknown control".to_owned()))?;
            Ok((guild_id, generation, op))
        }
        _ => Err(BotError::InvalidComponent("malformed custom ID".to_owned())),
    }
}

/// Build the control action rows for a Now Playing embed.
///
/// Discord allows at most five components per row, so playback controls and
/// volume controls are split across two rows.
pub fn control_rows(guild_id: u64, generation: u64, paused: bool) -> Vec<CreateActionRow> {
    let button = |op: ControlOp, label: &'static str, style: ButtonStyle| {
        CreateButton::new(control_custom_id(guild_id, generation, op))
            .label(label)
            .style(style)
    };
    vec![
        CreateActionRow::Buttons(vec![
            button(ControlOp::SeekBack, "⏪ -10 s", ButtonStyle::Secondary),
            button(
                ControlOp::PauseResume,
                if paused { "Reanudar" } else { "Pausar" },
                ButtonStyle::Secondary,
            ),
            button(ControlOp::Skip, "Saltar", ButtonStyle::Primary),
            button(ControlOp::Stop, "Detener", ButtonStyle::Danger),
            button(ControlOp::SeekForward, "⏩ +10 s", ButtonStyle::Secondary),
        ]),
        CreateActionRow::Buttons(vec![
            button(ControlOp::VolumeDown, "Vol. -", ButtonStyle::Secondary),
            button(ControlOp::VolumeUp, "Vol. +", ButtonStyle::Secondary),
        ]),
    ]
}

/// Navigation slots exposed by `/queue` pagination buttons.
///
/// The slot is part of every `custom_id` so that two buttons pointing at the
/// same page (for example all four buttons on a one-page queue) still carry
/// distinct IDs. Discord rejects duplicate `custom_id`s with
/// `COMPONENT_CUSTOM_ID_DUPLICATED` even when the buttons are disabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueAction {
    First,
    Prev,
    Next,
    Last,
}

impl QueueAction {
    fn code(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Prev => "prev",
            Self::Next => "next",
            Self::Last => "last",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        match code {
            "first" => Some(Self::First),
            "prev" => Some(Self::Prev),
            "next" => Some(Self::Next),
            "last" => Some(Self::Last),
            _ => None,
        }
    }
}

/// Resolve the page a navigation slot points at, clamped into `1..=pages`.
///
/// `page` is the page that was on screen when the button was rendered, so a
/// queue that grew or shrank between render and click still stays in bounds.
pub fn queue_target_page(action: QueueAction, page: u64, pages: u64) -> u64 {
    let pages = pages.max(1);
    let page = page.clamp(1, pages);
    match action {
        QueueAction::First => 1,
        QueueAction::Prev => page.saturating_sub(1).max(1),
        QueueAction::Next => page.saturating_add(1).min(pages),
        QueueAction::Last => pages,
    }
}

/// Build a queue-page custom ID under Discord's 100-character limit.
///
/// `page` is the page currently on screen; the action slot makes the ID unique
/// even when the destination page is shared with another button.
pub fn queue_custom_id(guild_id: u64, action: QueueAction, page: u64) -> String {
    format!("discordbot:queue:{guild_id}:{}:{page}", action.code())
}

/// Parse a queue-page custom ID strictly.
pub fn parse_queue_custom_id(raw: &str) -> Result<(u64, QueueAction, u64), BotError> {
    if raw.len() > 100 {
        return Err(BotError::InvalidComponent("custom ID too long".to_owned()));
    }
    let parts = raw.split(':').collect::<Vec<_>>();
    match parts.as_slice() {
        ["discordbot" | "wavemelo", "queue", guild_id, action, page] => {
            let action = QueueAction::from_code(action)
                .ok_or_else(|| BotError::InvalidComponent("unknown queue action".to_owned()))?;
            Ok((
                parse_canonical_u64(guild_id)?,
                action,
                parse_canonical_u64(page)?,
            ))
        }
        _ => Err(BotError::InvalidComponent("malformed custom ID".to_owned())),
    }
}

/// Build navigation buttons for a queue page.
pub fn queue_rows(guild_id: u64, page: u64, pages: u64) -> Vec<CreateActionRow> {
    let pages = pages.max(1);
    let page = page.clamp(1, pages);
    let button = |action: QueueAction, label: &'static str, disabled: bool| {
        CreateButton::new(queue_custom_id(guild_id, action, page))
            .label(label)
            .style(ButtonStyle::Secondary)
            .disabled(disabled)
    };
    vec![CreateActionRow::Buttons(vec![
        button(QueueAction::First, "Primero", page <= 1),
        button(QueueAction::Prev, "Anterior", page <= 1),
        button(QueueAction::Next, "Siguiente", page >= pages),
        button(QueueAction::Last, "Último", page >= pages),
    ])]
}

#[cfg(test)]
mod tests {
    use super::{
        control_custom_id, parse_control_custom_id, parse_queue_custom_id, queue_custom_id,
        queue_rows, queue_target_page, ControlOp, QueueAction,
    };
    use crate::error::BotError;
    use serenity::all::CreateActionRow;
    use std::collections::HashSet;

    /// Collect the IDs exactly as Discord receives them from the rendered rows.
    fn rendered_custom_ids(rows: &[CreateActionRow]) -> Vec<String> {
        let value = serde_json::to_value(rows).expect("action rows are serializable");
        value
            .as_array()
            .expect("rows serialize to an array")
            .iter()
            .flat_map(|row| {
                row["components"]
                    .as_array()
                    .expect("row has components")
                    .iter()
                    .map(|component| {
                        component["custom_id"]
                            .as_str()
                            .expect("button has a custom_id")
                            .to_owned()
                    })
            })
            .collect()
    }

    /// Page states that previously collided: one page renders four buttons that
    /// all resolve to page 1.
    const PAGINATION_STATES: [(u64, u64); 6] = [
        (1, 1), // single page / empty queue
        (1, 2), // first of two
        (2, 2), // last of two
        (1, 3), // first page
        (2, 3), // middle page
        (3, 3), // last page
    ];

    #[test]
    fn queue_custom_ids_are_unique_for_every_page_state() {
        for (page, pages) in PAGINATION_STATES {
            let rows = queue_rows(42, page, pages);
            let ids = rendered_custom_ids(&rows);
            assert_eq!(ids.len(), 4, "page {page}/{pages} renders four buttons");
            let unique: HashSet<&String> = ids.iter().collect();
            assert_eq!(
                unique.len(),
                ids.len(),
                "duplicate custom_id on page {page}/{pages}: {ids:?}"
            );
            for id in &ids {
                assert!(id.len() <= 100, "custom ID too long: {id}");
            }
        }
    }

    #[test]
    fn queue_custom_ids_encode_their_action_slot() {
        let ids = rendered_custom_ids(&queue_rows(42, 1, 1));
        assert_eq!(
            ids,
            vec![
                "discordbot:queue:42:first:1".to_owned(),
                "discordbot:queue:42:prev:1".to_owned(),
                "discordbot:queue:42:next:1".to_owned(),
                "discordbot:queue:42:last:1".to_owned()
            ]
        );
        for (id, action) in ids.iter().zip([
            QueueAction::First,
            QueueAction::Prev,
            QueueAction::Next,
            QueueAction::Last,
        ]) {
            assert_eq!(parse_queue_custom_id(id).unwrap(), (42, action, 1));
        }
    }

    #[test]
    fn queue_actions_resolve_into_bounds() {
        for (page, pages) in PAGINATION_STATES {
            for action in [
                QueueAction::First,
                QueueAction::Prev,
                QueueAction::Next,
                QueueAction::Last,
            ] {
                let target = queue_target_page(action, page, pages);
                assert!(
                    (1..=pages.max(1)).contains(&target),
                    "{action:?} on {page}/{pages} produced {target}"
                );
            }
        }
        assert_eq!(queue_target_page(QueueAction::First, 2, 3), 1);
        assert_eq!(queue_target_page(QueueAction::Prev, 1, 3), 1);
        assert_eq!(queue_target_page(QueueAction::Next, 3, 3), 3);
        assert_eq!(queue_target_page(QueueAction::Last, 2, 3), 3);
        // A shrunken queue clamps a stale on-screen page.
        assert_eq!(queue_target_page(QueueAction::Next, 9, 1), 1);
    }

    #[test]
    fn custom_ids_round_trip() {
        for op in [
            ControlOp::PauseResume,
            ControlOp::Skip,
            ControlOp::Stop,
            ControlOp::SeekBack,
            ControlOp::SeekForward,
            ControlOp::VolumeUp,
            ControlOp::VolumeDown,
        ] {
            let id = control_custom_id(123, 7, op);
            assert!(id.len() <= 100);
            assert_eq!(parse_control_custom_id(&id).unwrap(), (123, 7, op));
        }
    }

    #[test]
    fn accepts_legacy_wavemelo_custom_id_prefix() {
        // Buttons published before the rename carry the legacy prefix.
        assert_eq!(
            parse_control_custom_id("wavemelo:ctrl:42:3:skip").unwrap(),
            (42, 3, ControlOp::Skip)
        );
        assert_eq!(
            parse_queue_custom_id("wavemelo:queue:42:next:2").unwrap(),
            (42, QueueAction::Next, 2)
        );
    }

    #[test]
    fn rejects_malformed_and_unsafe_ids() {
        let valid = control_custom_id(1, 2, ControlOp::Skip);
        assert!(matches!(
            parse_control_custom_id(&valid.replace("discordbot", "discxordbot")),
            Err(BotError::InvalidComponent(_))
        ));
        assert!(matches!(
            parse_control_custom_id("discordbot:ctrl:01:2:skip"),
            Err(BotError::InvalidComponent(_))
        ));
        assert!(matches!(
            parse_control_custom_id("discordbot:ctrl:1:-2:skip"),
            Err(BotError::InvalidComponent(_))
        ));
        assert!(matches!(
            parse_control_custom_id("discordbot:ctrl:1:2:unknown"),
            Err(BotError::InvalidComponent(_))
        ));
        assert!(matches!(
            parse_control_custom_id("discordbot:ctrl:1:2"),
            Err(BotError::InvalidComponent(_))
        ));
        let long = format!("discordbot:ctrl:1:2:skip:{}", "x".repeat(100));
        assert!(matches!(
            parse_control_custom_id(&long),
            Err(BotError::InvalidComponent(_))
        ));
    }

    #[test]
    fn queue_ids_round_trip_and_reject_malformed_input() {
        let id = queue_custom_id(123, QueueAction::Next, 4);
        assert!(id.len() <= 100);
        assert_eq!(
            parse_queue_custom_id(&id).unwrap(),
            (123, QueueAction::Next, 4)
        );
        for invalid in [
            "discordbot:queue:01:next:2",  // non-canonical guild
            "discordbot:queue:1:next:-2",  // negative page
            "discordbot:queue:1:skip:2",   // control action
            "discordbot:queue:1:2",        // pre-slot ID shape
            "discordbot:queue:1:next",     // missing page
            "discordbot:queue:1:next:2:3", // trailing field
            "discordbot:ctrl:1:2:skip",
        ] {
            assert!(matches!(
                parse_queue_custom_id(invalid),
                Err(BotError::InvalidComponent(_))
            ));
        }
        let rows = queue_rows(1, 1, 3);
        assert_eq!(rows.len(), 1);
    }
}
