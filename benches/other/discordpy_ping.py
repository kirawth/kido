import discord

from discordpy_common import TOKEN


class Bot(discord.Client):
    async def setup_hook(self):
        await tree.sync()


bot = Bot(intents=discord.Intents.default())
tree = discord.app_commands.CommandTree(bot)


@tree.command(description="Answers with pong")
async def ping(interaction: discord.Interaction):
    await interaction.response.send_message("Pong!")


bot.run(TOKEN, log_handler=None)
