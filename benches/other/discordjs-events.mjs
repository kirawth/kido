// discord.js with its cache and a handler for every event of the mix.
import { Client, Events, GatewayIntentBits } from 'discord.js';
import { count } from './common.mjs';

const client = new Client({
  intents: Object.values(GatewayIntentBits).filter((bit) => typeof bit === 'number'),
  rest: { api: `${process.env.BENCH_API}/api` },
});
// discord.js drops some events about things that it does not know, so the raw ones are counted.
client.on('raw', (packet) => count(packet.t));
for (const event of [
  Events.MessageCreate, Events.MessageUpdate, Events.MessageDelete, Events.MessageReactionAdd, Events.MessageReactionRemove,
  Events.TypingStart, Events.PresenceUpdate, Events.GuildMemberAdd, Events.GuildMemberUpdate, Events.GuildMemberRemove,
  Events.VoiceStateUpdate, Events.ChannelUpdate, Events.GuildRoleUpdate,
]) {
  client.on(event, () => {});
}
client.once(Events.ClientReady, () => console.log('ready'));
await client.login(process.env.DISCORD_TOKEN);
