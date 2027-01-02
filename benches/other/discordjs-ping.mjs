import { Client, Events, GatewayIntentBits } from 'discord.js';

const client = new Client({ intents: [GatewayIntentBits.Guilds], rest: { api: `${process.env.BENCH_API}/api` } });
client.on(Events.InteractionCreate, async (interaction) => {
  if (interaction.isChatInputCommand() && interaction.commandName === 'ping') await interaction.reply('Pong!');
});
client.once(Events.ClientReady, () => client.application.commands.set([{ name: 'ping', description: 'Answers with pong' }]));
await client.login(process.env.DISCORD_TOKEN);
