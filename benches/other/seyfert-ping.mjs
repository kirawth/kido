import { Command, Declare, client } from './seyfert-common.mjs';

class Ping extends Command {
  async run(ctx) {
    await ctx.write({ content: 'Pong!' });
  }
}

const bot = client(1);
bot.commands.set([Declare({ name: 'ping', description: 'Answers with pong' })(Ping)]);
await bot.start();
await bot.uploadCommands();
