"""discord.py with its cache and a handler for every event of the mix."""

import asyncio
import os
import time

import discord
import psutil

from discordpy_common import TOKEN

EXPECTED = int(os.environ["BENCH_EXPECTED"])
GUILDS = int(os.environ["BENCH_GUILDS"])
KINDS = {
    "MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE", "MESSAGE_REACTION_ADD", "MESSAGE_REACTION_REMOVE", "TYPING_START",
    "PRESENCE_UPDATE", "GUILD_MEMBER_ADD", "GUILD_MEMBER_UPDATE", "GUILD_MEMBER_REMOVE", "VOICE_STATE_UPDATE", "CHANNEL_UPDATE",
    "GUILD_ROLE_UPDATE",
}


class Bot(discord.Client):
    filled = 0
    handled = 0
    started = None

    async def on_connect(self):
        print("ready", flush=True)

    # discord.py drops some events about things that it does not know, so the raw ones are counted.
    async def on_socket_event_type(self, kind):
        if kind == "GUILD_CREATE":
            self.filled += 1
            if self.filled == GUILDS:
                await asyncio.sleep(2)
                print("filled", psutil.Process().memory_info().rss, flush=True)
                self.started = time.process_time()
        elif self.started is not None and kind in KINDS:
            self.handled += 1
            if self.handled == EXPECTED:
                print("done", int((time.process_time() - self.started) * 1e6), flush=True)


async def nothing(*_):
    pass


bot = Bot(intents=discord.Intents.all(), chunk_guilds_at_startup=False)
for event in [
    "message", "message_edit", "message_delete", "reaction_add", "reaction_remove", "typing", "presence_update", "member_join",
    "member_update", "member_remove", "voice_state_update", "guild_channel_update", "guild_role_update",
]:
    setattr(bot, f"on_{event}", nothing)
bot.run(TOKEN, log_handler=None)
