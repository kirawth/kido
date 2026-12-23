import { DocsBody, DocsDescription, DocsPage, DocsTitle } from 'fumadocs-ui/layouts/docs/page';
import { createRelativeLink } from 'fumadocs-ui/mdx';
import type { Metadata } from 'next';
import { notFound } from 'next/navigation';
import { getMDXComponents } from '@/components/mdx';
import { site } from '@/lib/site';
import { source } from '@/lib/source';

type Props = { params: Promise<{ slug?: string[] }> };

async function find({ params }: Props) {
  return source.getPage((await params).slug) ?? notFound();
}

export default async function Page(props: Props) {
  const page = await find(props);
  const { body: Body, toc } = await page.data.load();
  return (
    <DocsPage toc={toc}>
      <DocsTitle>{page.data.title}</DocsTitle>
      <DocsDescription>{page.data.description}</DocsDescription>
      <DocsBody>
        <Body components={getMDXComponents({ a: createRelativeLink(source, page) })} />
        <p className="mt-12 text-sm">
          <a href={`${site.repository}/edit/main/web/content/docs/${page.path}`}>Improve this page on GitHub</a>
        </p>
      </DocsBody>
    </DocsPage>
  );
}

export function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: Props): Promise<Metadata> {
  const page = await find(props);
  const { title, description } = page.data;
  return {
    title,
    description,
    alternates: { canonical: page.url },
    openGraph: { title, description, url: page.url, images: `/og/${[...page.slugs, 'docs.png'].join('/')}` },
  };
}
