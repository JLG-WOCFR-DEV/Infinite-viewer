import { Tooltip } from '@base-ui/react/tooltip';
import type { PropsWithChildren } from 'react';

export function ViewerTooltipProvider({ children }: PropsWithChildren) {
  return (
    <Tooltip.Provider delay={480} closeDelay={40} timeout={320}>
      {children}
    </Tooltip.Provider>
  );
}
