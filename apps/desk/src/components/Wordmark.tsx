import React from 'react';

export function Wordmark({ subtle = false }: { subtle?: boolean }) {
  return (
    <span className={`wordmark${subtle ? ' wordmark-subtle' : ''}`} aria-label="HAOPaper 研究台">
      <span className="wordmark-glyph" aria-hidden="true">
        H
      </span>
      <span className="wordmark-name">HAOPaper</span>
      <span className="wordmark-divider" aria-hidden="true" />
      <span className="wordmark-desk">研究台</span>
    </span>
  );
}
