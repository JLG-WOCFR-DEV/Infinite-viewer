import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { IconButton } from './icon-button';
import { ViewerTooltipProvider } from './tooltip-provider';

describe('IconButton', () => {
  it('preserves its accessible name and native disabled state', () => {
    const markup = renderToStaticMarkup(
      <ViewerTooltipProvider>
        <IconButton label="Open library" icon={<span aria-hidden="true">+</span>} disabled />
      </ViewerTooltipProvider>,
    );

    const triggerTag = markup.match(/<button\b[^>]*>/)?.[0];

    expect(triggerTag).toContain('aria-label="Open library"');
    expect(triggerTag).toMatch(/(?:^|\s)disabled(?:=""|(?=[\s>]))/);
  });

  it('leaves an enabled trigger natively enabled', () => {
    const markup = renderToStaticMarkup(
      <ViewerTooltipProvider>
        <IconButton label="Open library" icon={<span aria-hidden="true">+</span>} />
      </ViewerTooltipProvider>,
    );
    const triggerTag = markup.match(/<button\b[^>]*>/)?.[0];

    expect(triggerTag).not.toMatch(/(?:^|\s)disabled(?:=""|(?=[\s>]))/);
  });

  it('exposes active state as a pressed button', () => {
    const markup = renderToStaticMarkup(
      <ViewerTooltipProvider>
        <IconButton label="Grid" icon={<span aria-hidden="true">#</span>} active />
      </ViewerTooltipProvider>,
    );

    expect(markup.match(/<button\b[^>]*>/)?.[0]).toContain('aria-pressed="true"');
  });
});
