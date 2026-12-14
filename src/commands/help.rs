//! Display a categorized list of available commands.

use poise::CreateReply;

use crate::error::BotError;
use crate::state::BotData;

/// Command category for grouping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Category {
    Playback,
    Queue,
    Voice,
    Settings,
    Utility,
}

impl Category {
    fn as_str(self) -> &'static str {
        match self {
            Self::Playback => "Reproducción",
            Self::Queue => "Cola",
            Self::Voice => "Voz",
            Self::Settings => "Ajustes",
            Self::Utility => "Utilidades",
        }
    }

    fn order(self) -> u8 {
        match self {
            Self::Playback => 0,
            Self::Queue => 1,
            Self::Voice => 2,
            Self::Settings => 3,
            Self::Utility => 4,
        }
    }
}

/// Commands grouped under a category, keyed by category order.
type CommandGroups = std::collections::BTreeMap<u8, (Category, Vec<(&'static str, &'static str)>)>;

fn classify(name: &str) -> Category {
    match name {
        "play" | "playnext" | "search" | "replay" | "previous" | "skip" | "voteskip" | "stop"
        | "pause" | "resume" | "seek" | "now_playing" | "loop_mode" | "filter" | "eq" | "radio"
        | "autoplay" => Category::Playback,
        "queue" | "queueremove" | "queuejump" | "queuemove" | "queueclear" | "shuffleq"
        | "history" | "playlist" => Category::Queue,
        "join" | "leave" | "247" => Category::Voice,
        "volume" | "settings" => Category::Settings,
        "ping" | "help" | "lyrics" => Category::Utility,
        _ => Category::Utility,
    }
}

/// Muestra todos los comandos disponibles agrupados por categoría.
#[poise::command(slash_command, guild_only)]
pub async fn help(ctx: poise::Context<'_, BotData, BotError>) -> Result<(), BotError> {
    let framework = ctx.framework();
    let commands = &framework.options().commands;

    let mut groups = CommandGroups::new();

    for cmd in commands {
        let category = classify(&cmd.name);
        let description = cmd
            .description
            .as_deref()
            .unwrap_or("Sin descripción disponible");
        groups
            .entry(category.order())
            .or_insert_with(|| (category, Vec::new()))
            .1
            .push((&cmd.name, description));
    }

    let mut embed = serenity::all::CreateEmbed::new()
        .title("Comandos de Discord Bot")
        .color(0x0034_98DB);

    for (_order, (category, cmds)) in groups {
        let mut value = String::new();
        for (name, description) in cmds {
            let line = format!("`/{name}` — {description}\n");
            if value.len() + line.len() > 1024 {
                value.push_str("…y más\n");
                break;
            }
            value.push_str(&line);
        }
        embed = embed.field(category.as_str(), value, false);
    }

    embed = embed.footer(serenity::all::CreateEmbedFooter::new(
        "Usa /play para empezar • /queue para ver la cola",
    ));

    ctx.send(CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{classify, Category};

    #[test]
    fn classifies_every_registered_command() {
        for name in [
            "play",
            "playnext",
            "search",
            "replay",
            "previous",
            "skip",
            "voteskip",
            "stop",
            "pause",
            "resume",
            "seek",
            "now_playing",
            "loop_mode",
            "filter",
            "eq",
            "radio",
            "autoplay",
        ] {
            assert_eq!(classify(name), Category::Playback, "{name}");
        }
        for name in [
            "queue",
            "queueremove",
            "queuejump",
            "queuemove",
            "queueclear",
            "shuffleq",
            "history",
            "playlist",
        ] {
            assert_eq!(classify(name), Category::Queue, "{name}");
        }
        for name in ["join", "leave", "247"] {
            assert_eq!(classify(name), Category::Voice, "{name}");
        }
        assert_eq!(classify("volume"), Category::Settings);
        assert_eq!(classify("settings"), Category::Settings);
        for name in ["ping", "help", "lyrics", "stats"] {
            assert_eq!(classify(name), Category::Utility, "{name}");
        }
    }
}
