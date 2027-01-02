"""What the discord.py bots share: they talk to the stand-in for Discord."""

import os

import discord
import yarl

API = os.environ["BENCH_API"]
TOKEN = os.environ["DISCORD_TOKEN"]
discord.http.Route.BASE = f"{API}/api/v10"
# It connects to this one first and not to the one that the API names.
discord.gateway.DiscordWebSocket.DEFAULT_GATEWAY = yarl.URL(os.environ["BENCH_GATEWAY"])
