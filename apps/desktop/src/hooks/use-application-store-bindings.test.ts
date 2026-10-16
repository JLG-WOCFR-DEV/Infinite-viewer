import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { useApplicationStoreBindings } from './use-application-store-bindings';

function Probe() {
  const bindings = useApplicationStoreBindings();
  return createElement('output', null, String(bindings.compareLinked));
}

describe('application store bindings', () => {
  it('exposes the comparison link preference consumed by native synchronization', () => {
    expect(renderToStaticMarkup(createElement(Probe))).toBe('<output>true</output>');
  });
});
