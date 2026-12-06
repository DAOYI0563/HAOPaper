import React, { useMemo } from 'react';
import { marked } from 'marked';
import DOMPurify from 'dompurify';
import katex from 'katex';
import type { ObjectRef } from '../types';

marked.setOptions({
  gfm: true,
  breaks: true,
});

interface RichTextProps {
  content: string;
  className?: string;
  onOpenCitation?: (ref: ObjectRef) => void;
}

const RECORD_LINK_RE = /\[([^\]]+)\]\(haopaper:\/\/record\/([A-Za-z0-9_-]{1,128})\/(\d+)\)/g;

/**
 * Renders full academic Markdown + LaTeX math (KaTeX) + clickable HAOPaper
 * internal record citations `[label](haopaper://record/<id>/<rev>)`.
 * Math expressions are tokenized prior to Markdown parsing so underscores and
 * backslashes inside formulas are never mangled by Markdown emphasis rules.
 */
function renderAcademicHtml(rawInput: unknown): string {
  const raw = typeof rawInput === 'string' ? rawInput : rawInput == null ? '' : String(rawInput);
  const mathTokens: string[] = [];
  const stashMath = (tex: string, displayMode: boolean) => {
    const idx = mathTokens.length;
    try {
      mathTokens.push(
        katex.renderToString(tex.trim(), {
          displayMode,
          throwOnError: false,
          strict: 'ignore',
        }),
      );
    } catch {
      mathTokens.push(`<code>${tex}</code>`);
    }
    return displayMode ? `\n\n@@MATH_BLOCK_${idx}@@\n\n` : `@@MATH_INLINE_${idx}@@`;
  };

  // Preserve fenced code blocks from math scanning
  const codeBlocks: string[] = [];
  let text = raw.replace(/```[\s\S]*?```/g, (m) => {
    const idx = codeBlocks.length;
    codeBlocks.push(m);
    return `@@CODE_BLOCK_${idx}@@`;
  });

  // Extract internal haopaper://record citations before DOMPurify strips custom protocols
  const citations: Array<{ label: string; id: string; rev: number }> = [];
  text = text.replace(RECORD_LINK_RE, (_m, label: string, id: string, revStr: string) => {
    const rev = Number(revStr);
    if (!Number.isFinite(rev) || rev <= 0) return label;
    const idx = citations.length;
    citations.push({ label, id, rev });
    return `@@HAO_CITE_${idx}@@`;
  });

  // Block math: $$...$$ and \[...\]
  text = text.replace(/\$\$([\s\S]+?)\$\$/g, (_m, tex) => stashMath(tex, true));
  text = text.replace(/\\\[([\s\S]+?)\\\]/g, (_m, tex) => stashMath(tex, true));

  // Inline math: $...$ (avoid matching currency like $5) and \(...\)
  text = text.replace(/\\\((.+?)\\\)/g, (_m, tex) => stashMath(tex, false));
  text = text.replace(/(?<!\$)\$(?!\$|\s)([^$\n]+?)(?<!\s|\$)\$(?!\$)/g, (_m, tex) =>
    stashMath(tex, false),
  );

  // Restore fenced code blocks
  text = text.replace(/@@CODE_BLOCK_(\d+)@@/g, (_m, i) => codeBlocks[Number(i)] ?? '');

  const parsed = marked.parse(text, { async: false }) as string;

  let clean = DOMPurify.sanitize(parsed, {
    ADD_ATTR: ['data-record-id', 'data-record-rev', 'target', 'rel'],
  });

  clean = clean.replace(/@@MATH_(?:BLOCK|INLINE)_(\d+)@@/g, (_m, i) => mathTokens[Number(i)] ?? '');
  clean = clean.replace(/@@HAO_CITE_(\d+)@@/g, (_m, i) => {
    const c = citations[Number(i)];
    if (!c) return '';
    const safeLabel = DOMPurify.sanitize(c.label, { ALLOWED_TAGS: [] });
    return `<button type="button" class="hao-cite-chip" data-record-id="${c.id}" data-record-rev="${c.rev}" title="查看证据溯源 (${c.id} v${c.rev})">${safeLabel}</button>`;
  });

  return clean;
}

export const RichText: React.FC<RichTextProps> = ({ content, className = '', onOpenCitation }) => {
  const html = useMemo(() => renderAcademicHtml(content || ''), [content]);

  const handleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const target = (e.target as HTMLElement)?.closest?.('.hao-cite-chip') as HTMLElement | null;
    if (!target || !onOpenCitation) return;
    const id = target.dataset.recordId;
    const rev = Number(target.dataset.recordRev);
    if (id && Number.isFinite(rev) && rev > 0) {
      e.preventDefault();
      onOpenCitation({ id, revision: rev });
    }
  };

  return (
    <div
      className={`hao-prose ${className}`}
      onClick={handleClick}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
};
