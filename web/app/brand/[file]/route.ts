import { readdirSync } from 'node:fs';
import { repositoryFile } from '@/lib/repository';

export const dynamic = 'force-static';
export const dynamicParams = false;

export function generateStaticParams() {
  return readdirSync('../brand').map((file) => ({ file }));
}

export async function GET(_: Request, { params }: { params: Promise<{ file: string }> }) {
  const { file } = await params;
  return new Response(repositoryFile(`brand/${file}`), { headers: { 'Content-Type': 'image/svg+xml' } });
}
