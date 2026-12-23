import { notFound } from 'next/navigation';
import { ImageResponse } from 'next/og';
import { brandImage } from '@/lib/repository';
import { site } from '@/lib/site';
import { source } from '@/lib/source';

export const dynamic = 'force-static';
export const dynamicParams = false;

const HOME = 'home.png';

export function generateStaticParams() {
  return [{ slug: [HOME] }, ...source.getPages().map((page) => ({ slug: [...page.slugs, 'docs.png'] }))];
}

/** The image that other sites show beside a link. */
export async function GET(_: Request, { params }: { params: Promise<{ slug: string[] }> }) {
  const { slug } = await params;
  const page = slug[0] === HOME ? undefined : (source.getPage(slug.slice(0, -1)) ?? notFound());
  const title = page?.data.title ?? site.tagline;
  const text = page?.data.description ?? 'A Rust framework for Discord bots';
  return new ImageResponse(
    <div
      style={{
        width: '100%',
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        padding: 72,
        background: '#15122B',
        color: '#FFFFFF',
      }}
    >
      <img src={brandImage('kido-logo-dark.svg')} width={241} height={90} />
      <div style={{ display: 'flex', flexDirection: 'column', gap: 24 }}>
        <div style={{ display: 'flex', width: 120, height: 14, background: '#FFD23F' }} />
        <div style={{ fontSize: page ? 76 : 104, fontWeight: 700, lineHeight: 1.05 }}>{title}</div>
        <div style={{ fontSize: 34, lineHeight: 1.35, color: '#CFCBEA' }}>{text}</div>
      </div>
    </div>,
    { width: 1200, height: 630 },
  );
}
