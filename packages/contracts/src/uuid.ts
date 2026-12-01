import { Schema } from 'effect';

/**
 * Case-insensitive 8-4-4-4-12 hexadecimal UUID, matching Effect 3's `Schema.UUID`.
 *
 * Effect 4's `Schema.isUUID()` additionally requires RFC version (1-8) and variant
 * nibbles. Identifiers already stored in libraries and rename journals were validated
 * with the permissive v3 rule, so this schema keeps them loadable.
 */
export const UuidSchema = Schema.String.check(
  Schema.isPattern(/^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/i, {
    expected: 'a UUID',
  }),
);
