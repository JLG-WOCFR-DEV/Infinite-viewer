import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { IconButton } from './icon-button';
import { AtlasTooltipProvider } from './tooltip-provider';

describe('IconButton', () => {
  it('preserves its accessible name and native disabled state', () => {
    const markup = renderToStaticMarkup(
      <AtlasTooltipProvider>
        <IconButton label="Open library" icon={<span aria-hidden="true">+</span>} disabled />
      </AtlasTooltipProvider>,
    );

    const triggerTag = markup.match(/<button\b[^>]*>/)?.[0];

    expect(triggerTag).toContain('aria-label="Open library"');
    expect(triggerTag).toMatch(/(?:^|\s)disabled(?:=""|(?=[\s>]))/);
  });

  it('leaves an enabled trigger natively enabled', () => {
    const markup = renderToStaticMarkup(
      <AtlasTooltipProvider>
        <IconButton label="Open library" icon={<span aria-hidden="true">+</span>} />
      </AtlasTooltipProvider>,
    );
    const triggerTag = markup.match(/<button\b[^>]*>/)?.[0];

    expect(triggerTag).not.toMatch(/(?:^|\s)disabled(?:=""|(?=[\s>]))/);
  });

  it('exposes active state as a pressed button', () => {
    const markup = renderToStaticMarkup(
      <AtlasTooltipProvider>
        <IconButton label="Grid" icon={<span aria-hidden="true">#</span>} active />
      </AtlasTooltipProvider>,
    );

    expect(markup.match(/<button\b[^>]*>/)?.[0]).toContain('aria-pressed="true"');
  });
});
