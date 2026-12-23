import { readFileSync } from 'node:fs';
import path from 'node:path';
import { extractCodeRegion } from 'fumadocs-core/mdx-plugins/remark-include';

/** Reads a file of the repository that this site is part of. */
export function repositoryFile(file: string): string {
  return readFileSync(path.join(process.cwd(), '..', file), 'utf8').replaceAll('\r\n', '\n');
}

/** Code between `// #region name` and `// #endregion` in a file that is compiled in CI. */
export function sample(file: string, region: string): string {
  const code = extractCodeRegion(repositoryFile(file), region);
  if (code === undefined) throw new Error(`${file} has no region ${region}`);
  return code.trim();
}

/** A logo as an address that fits into an image. */
export function brandImage(file: string): string {
  return `data:image/svg+xml;base64,${Buffer.from(repositoryFile(`brand/${file}`)).toString('base64')}`;
}
