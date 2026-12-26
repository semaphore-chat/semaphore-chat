/**
 * The inline panel a DM shows when its call is not the one you are in (`dmCallMode`, from `data/dmCall`): a call you
 * can join, one that is ringing you, or your own call coming back after a reload. Presentational: the people and the
 * actions come from the screen, which also places it (under the conversation's header, over the message list).
 *
 * - `available`: who is in the call (up to four faces and "+N"), how many, and Join call;
 * - `ringing`: "{caller} is calling…", Join (`positive`: it answers) and Decline;
 * - `rejoining`: "Rejoining…" with nothing to press (the connection is being recovered);
 * - `elsewhere`: while you are in another call, Join says what it does: "Joining moves you from {name}".
 */
import { useId, type JSX } from 'react';
import { AvatarStack, Button, Card, Spinner, Stack, Text } from '../../../../kit';

export interface DmCallPromptPerson {
  name: string;
  /** The person's picture, already loaded (the screen resolves its file id). */
  src?: string;
  /** The person's own colour, `#rrggbb`, for their initials. */
  colour?: string;
}

export interface DmCallPromptProps {
  mode: 'available' | 'ringing' | 'rejoining';
  /** Who is in the call (available) or who is calling (ringing). */
  people?: DmCallPromptPerson[];
  /** How many are in the call, when more than `people` lists. Default `people.length`. */
  count?: number;
  /** Ringing: who is calling. */
  caller?: string;
  /** Your other call's name, when you are in one: joining moves you from it. */
  elsewhere?: string | null;
  onJoin?(): void;
  onDecline?(): void;
}

/** How many faces show before the "+N". */
const FACES = 4;

function inTheCall(count: number): string {
  return count === 1 ? '1 in the call' : `${count} in the call`;
}

export function DmCallPrompt({
  mode,
  people = [],
  count = people.length,
  caller,
  elsewhere = null,
  onJoin,
  onDecline,
}: DmCallPromptProps): JSX.Element {
  const hintId = useId();
  if (mode === 'rejoining') {
    return (
      <Card padding="md">
        <Stack direction="row" gap="md">
          <Spinner size="md" />
          <span role="status">
            <Text variant="body">Rejoining…</Text>
          </span>
        </Stack>
      </Card>
    );
  }
  const ringing = mode === 'ringing';
  const headline = ringing ? `${caller ?? 'Someone'} is calling…` : inTheCall(count);
  return (
    <Card padding="md">
      {/* One row where it fits (who, then the buttons at the end); on a phone the buttons wrap under the text. */}
      <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 12 }}>
        <div style={{ flex: '1 1 220px', minWidth: 0, display: 'flex', alignItems: 'center', gap: 12 }}>
          {people.length > 0 && <AvatarStack people={people} max={FACES} size="md" total={count} />}
          <Stack fill gap="xs">
            <Text variant="bodyStrong" as="p" truncate>
              {headline}
            </Text>
            {!ringing && count > 0 && people.length > 0 && (
              <Text variant="meta" tone="secondary" truncate>
                {people.map((person) => person.name).join(', ')}
              </Text>
            )}
            {elsewhere !== null && (
              <span id={hintId}>
                <Text variant="meta" tone="secondary">
                  {`Joining moves you from ${elsewhere}`}
                </Text>
              </span>
            )}
          </Stack>
        </div>
        <Stack direction="row" gap="sm" wrap>
          <Button variant={ringing ? 'positive' : 'primary'} onClick={onJoin} aria-describedby={elsewhere !== null ? hintId : undefined}>
            Join call
          </Button>
          {ringing && (
            <Button variant="soft" onClick={onDecline}>
              Decline
            </Button>
          )}
        </Stack>
      </div>
    </Card>
  );
}
