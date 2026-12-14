use poise::CreateReply;
use serenity::model::guild::Role;
use serenity::model::id::GuildId;

use crate::error::BotError;
use crate::state::BotData;
use crate::ui::embeds;

fn command_guild(ctx: poise::Context<'_, BotData, BotError>) -> Result<GuildId, BotError> {
    ctx.guild_id()
        .ok_or_else(|| BotError::Voice("this command must be used in a guild".to_owned()))
}

/// Consulta o cambia los ajustes del servidor.
#[poise::command(slash_command, guild_only)]
pub async fn settings(
    ctx: poise::Context<'_, BotData, BotError>,
    #[description = "Rol DJ para comandos destructivos"] dj_role: Option<Role>,
    #[description = "Quitar el rol DJ configurado"] clear_dj: Option<bool>,
    #[description = "Idioma del servidor: es, en o default"] language: Option<String>,
) -> Result<(), BotError> {
    let guild_id = command_guild(ctx)?;
    {
        // The cache guard is not Send: drop it before the first await.
        let member = ctx.author_member().await.ok_or(BotError::NotManager)?;
        let guild = ctx.cache().guild(guild_id).ok_or(BotError::NotManager)?;
        if !crate::dj::is_manager(&guild, &member) {
            return Err(BotError::NotManager);
        }
    }
    let data = ctx.data();

    // Validate the language first so an invalid value never leaves a
    // partial change (for example, a persisted DJ role) behind.
    let requested_locale = match language.as_deref().map(str::trim) {
        None => None,
        Some(value) if value.eq_ignore_ascii_case("default") => Some(None),
        Some(value) => Some(Some(
            crate::i18n::Locale::parse(value)
                .ok_or_else(|| BotError::InvalidLocale(value.to_owned()))?,
        )),
    };

    let mut changes = Vec::new();
    if clear_dj.unwrap_or(false) {
        data.settings
            .set_dj_role(guild_id.get(), None)
            .map_err(|error| BotError::Settings(error.to_string()))?;
        changes.push("Rol DJ eliminado.".to_owned());
    } else if let Some(role) = dj_role {
        data.settings
            .set_dj_role(guild_id.get(), Some(role.id.get()))
            .map_err(|error| BotError::Settings(error.to_string()))?;
        changes.push(format!("Rol DJ: <@&{}>.", role.id));
    }
    if let Some(locale) = requested_locale {
        data.settings
            .set_locale(guild_id.get(), locale.map(crate::i18n::Locale::code))
            .map_err(|error| BotError::Settings(error.to_string()))?;
        match locale {
            Some(locale) => changes.push(format!("Idioma: {}.", locale.code())),
            None => changes.push("Idioma: predeterminado (es).".to_owned()),
        }
    }

    let (title, description) = if changes.is_empty() {
        let current = data.settings.get(guild_id.get());
        let dj = match current.dj_role {
            Some(role) => format!("Rol DJ actual: <@&{role}>."),
            None => "No hay rol DJ configurado; todos pueden usar los comandos.".to_owned(),
        };
        let locale = crate::i18n::locale_from_setting(current.locale.as_deref());
        (
            "Ajustes del servidor",
            format!("{dj}\nIdioma actual: {}.", locale.code()),
        )
    } else {
        ("Ajustes actualizados", changes.join("\n"))
    };

    ctx.send(CreateReply::default().embed(embeds::info(title, description)))
        .await?;
    Ok(())
}
