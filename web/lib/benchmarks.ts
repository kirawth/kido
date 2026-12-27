import { repositoryFile } from './repository';

export type Bar = { name: string; value: string; share: number };

/** One column of a table in `benches/README.md`, so that the site cannot show other numbers than the ones measured. */
export function benchmark(before: string, column = 1): Bar[] {
  const [, rest] = repositoryFile('benches/README.md').split(`${before}\n`);
  const table = rest?.slice(rest.indexOf('\n|') + 1).split('\n\n')[0];
  const rows = (table?.split('\n').slice(2) ?? []).map((row) => {
    const cells = row.split('|').map((cell) => cell.replaceAll('**', '').trim());
    const [name = '', value = ''] = [cells[1], cells[column + 1]];
    return { name, value, number: Number.parseFloat(value.replaceAll(',', '')) };
  });
  if (rows.length === 0 || rows.some(({ number }) => !(number > 0))) throw new Error(`no numbers after ${before}`);
  const most = Math.max(...rows.map(({ number }) => number));
  return rows.map(({ name, value, number }) => ({ name, value, share: number / most }));
}
