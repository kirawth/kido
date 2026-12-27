import { parse } from 'smol-toml';
import { repositoryFile } from '@/lib/repository';

type Coverage = {
  /** Operations that a later version will have. */
  planned?: Record<string, { operations: string[] }>;
  documented: { operations: string[]; gateway_events: string[]; webhook_events: string[] };
  /** Listed by Discord, but not sent to applications. */
  unavailable: { webhook_events: string[] };
};

const METHODS = ['get', 'post', 'put', 'patch', 'delete'];

/** What the REST part of Kido covers, from the same file that a test compares with the code. */
export function Coverage() {
  const { planned = {}, documented, unavailable } = parse(repositoryFile('api-coverage.toml')) as Coverage;
  const versions = new Map(
    Object.entries(planned).flatMap(([version, { operations }]) => operations.map((name) => [name, version] as const)),
  );
  const { paths } = JSON.parse(repositoryFile('spec/openapi.json')) as { paths: Record<string, object> };
  const inSpec = Object.entries(paths).flatMap(([path, item]) =>
    METHODS.filter((method) => method in item).map((method) => `${method.toUpperCase()} ${path}`),
  );
  const groups = Map.groupBy([...inSpec, ...documented.operations], (name) => name.split('/')[1] ?? '');
  const covered = inSpec.filter((name) => !versions.has(name)).length;

  return (
    <>
      <p>
        Kido has a typed method for <strong>{covered}</strong> of the{' '}
        {inSpec.length} operations in Discord&apos;s OpenAPI spec, for {documented.operations.length} more that only
        Discord&apos;s documentation has, and a type for all {documented.gateway_events.length} gateway events and{' '}
        {documented.webhook_events.length - unavailable.webhook_events.length} webhook events.
      </p>
      {[...groups].sort().map(([group, names]) => {
        const missing = names.filter((name) => versions.has(name)).length;
        return (
          <details key={group} className="border-b py-2">
            <summary className="cursor-pointer font-medium">
              /{group}{' '}
              <span className="font-normal text-fd-muted-foreground">
                {names.length - missing} of {names.length}
              </span>
            </summary>
            <table className="text-sm">
              <thead>
                <tr>
                  <th>Operation</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {names.map((name) => (
                  <tr key={name}>
                    <td className="break-all font-mono text-xs">{name}</td>
                    <td className="whitespace-nowrap">
                      {versions.has(name) ? `Planned for ${versions.get(name)}` : 'Covered'}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </details>
        );
      })}
    </>
  );
}
