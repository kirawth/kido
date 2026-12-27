'use client';

import { useEffect, useState } from 'react';

const SHARDS = 8;
const PROCESSES = ['a', 'b', 'c'] as const;

type Cluster = {
  /** Which processes run. */
  running: readonly boolean[];
  /** The process of each shard. `null` while the others wait for the lease of a killed one. */
  owners: readonly (number | null)[];
};

const START: Cluster = { running: [true, true, true], owners: [0, 0, 0, 1, 1, 1, 2, 2] };

function loads({ running, owners }: Cluster) {
  const all = running.map((runs, process) => ({
    process,
    runs,
    shards: owners.filter((owner) => owner === process).length,
  }));
  return all.filter(({ runs }) => runs).sort((a, b) => a.shards - b.shards);
}

/** One step towards an even share, or the same cluster if there is none to take. */
function settle(cluster: Cluster): Cluster {
  const processes = loads(cluster);
  const [least, most] = [processes[0], processes.at(-1)];
  if (!least || !most) return cluster;
  const free = cluster.owners.indexOf(null);
  const moving = free >= 0 ? free : most.shards - least.shards > 1 ? cluster.owners.lastIndexOf(most.process) : -1;
  if (moving < 0) return cluster;
  return { ...cluster, owners: cluster.owners.map((owner, shard) => (shard === moving ? least.process : owner)) };
}

function describe({ running, owners }: Cluster) {
  const waiting = owners.filter((owner) => owner === null).length;
  if (!running.includes(true)) return 'Nothing runs. Discord keeps the sessions for a while, so start a process again.';
  if (waiting > 0) return `${waiting} shards wait for a new process. Discord keeps their events until then.`;
  return `All ${SHARDS} shards are connected, and no event is missing.`;
}

/** Processes to kill and start again, with the shards moving between them. */
export function ClusterDemo() {
  const [cluster, setCluster] = useState(START);

  useEffect(() => {
    const next = settle(cluster);
    if (next === cluster) return;
    // Taking over starts after the lease has run out. The steps after that are quick.
    const fresh = cluster.owners.filter((owner) => owner === null).length;
    const timer = setTimeout(() => setCluster(next), fresh > 0 ? 700 : 350);
    return () => clearTimeout(timer);
  }, [cluster]);

  const toggle = (process: number) =>
    setCluster(({ running, owners }) => ({
      running: running.map((runs, other) => (other === process ? !runs : runs)),
      owners: owners.map((owner) => (owner === process ? null : owner)),
    }));

  return (
    <div>
      <ul className="grid grid-cols-1 gap-px overflow-hidden rounded-lg border bg-fd-border md:grid-cols-3">
        {PROCESSES.map((name, process) => {
          const runs = cluster.running[process];
          const shards = cluster.owners.flatMap((owner, shard) => (owner === process ? [shard] : []));
          return (
            <li key={name} className="flex flex-col gap-5 bg-fd-background p-5 sm:p-6">
              <div className="flex items-center justify-between gap-4">
                <h3 className={`font-mono text-lg font-semibold ${runs ? '' : 'text-fd-muted-foreground line-through'}`}>
                  process {name}
                </h3>
                <button
                  type="button"
                  onClick={() => toggle(process)}
                  className="cursor-pointer rounded border border-fd-foreground px-3 py-1.5 text-sm font-semibold hover:bg-fd-foreground hover:text-fd-background"
                >
                  {runs ? 'Kill' : 'Start'}
                  <span className="sr-only"> process {name}</span>
                </button>
              </div>
              <ul aria-label={`Shards of process ${name}`} className="flex min-h-44 flex-col gap-2 md:min-h-60">
                {shards.map((shard) => (
                  <li
                    key={shard}
                    className="arrive stroke bg-yellow py-1.5 pr-8 pl-3 font-mono text-sm font-semibold text-ink"
                  >
                    shard {shard}
                  </li>
                ))}
              </ul>
            </li>
          );
        })}
      </ul>
      <p aria-live="polite" className="mt-5 font-medium">
        {describe(cluster)}
      </p>
    </div>
  );
}
