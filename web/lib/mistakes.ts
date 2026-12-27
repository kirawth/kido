import { repositoryFile } from './repository';

/** An error of the compiler from the tests of the macros, which compare it with what the compiler says. */
export function mistake(file: string, message: string): string {
  const errors = repositoryFile(`crates/kido/tests/mistakes/${file}.stderr`).split('\n\n');
  const error = errors.find((text) => text.startsWith(`error: ${message}`));
  if (!error) throw new Error(`${file} has no error ${message}`);
  return error.trimEnd().replace('tests/mistakes/', 'src/');
}
