/**
 * The "New message" people picker (shell/lounge/pieces/inbox/NewDmSheet.tsx, C4 I1b), open over the chat template: a
 * centred panel at tablet and desktop width, a bottom sheet on a phone. The search is typed and the picks toggle in
 * every story (the view holds its own state here); the connected sheet is in `lounge-frame--inbox-*`.
 */
import { useState, type JSX } from 'react';
import { AvatarCacheProvider } from '../../contexts/AvatarCacheContext';
import type { DmPerson, NewDmSearchStatus } from '../../data/inbox';
import { NewDmSheet } from '../../shell/lounge/pieces/inbox/NewDmSheet';
import type { ModeName } from '../../theme/derive/derivePalette';
import { LoungePiecesFrame } from '../fixtures/LoungePiecesFrame';
import { SampleDock } from '../fixtures/layoutSamples';

const person = (id: string, name: string): DmPerson => ({ id, name, username: name, avatarFileId: null });

const PEOPLE: readonly DmPerson[] = [
  person('u-aiko', 'aiko'),
  person('u-gracie', 'gracie'),
  person('u-dropbear', 'dropbear'),
  person('u-pri', 'pri'),
  person('u-mx', 'a name that is much too long to fit on one line of the picker, truly'),
];

interface Options {
  mode?: ModeName;
  query?: string;
  status?: NewDmSearchStatus;
  people?: readonly DmPerson[];
  picked?: readonly string[];
  creating?: boolean;
}

function Story({ mode = 'dark', query = 'a', status = 'ready', people = PEOPLE, picked = [], creating = false }: Options): JSX.Element {
  const [text, setText] = useState(query);
  const [selected, setSelected] = useState<DmPerson[]>(() => PEOPLE.filter((p) => picked.includes(p.id)));
  return (
    <LoungePiecesFrame mode={mode} dock={() => <SampleDock />}>
      <AvatarCacheProvider>
      <NewDmSheet
        open
        onClose={() => undefined}
        query={text}
        onQueryChange={setText}
        status={status}
        people={people}
        selected={selected}
        onToggle={(p) => setSelected((cur) => (cur.some((c) => c.id === p.id) ? cur.filter((c) => c.id !== p.id) : [...cur, p]))}
        onRetry={() => undefined}
        creating={creating}
        onCreate={() => undefined}
      />
      </AvatarCacheProvider>
    </LoungePiecesFrame>
  );
}

/** Nothing typed yet: the hint, and Message off. */
export const Idle = () => <Story query="" status="idle" />;

/** Idle, light. */
export const IdleLight = () => <Story mode="light" query="" status="idle" />;

/** The people the search found (one with a name too long for its line). */
export const Results = () => <Story />;

/** Results, light. */
export const ResultsLight = () => <Story mode="light" />;

/** One picked: a chip above the results, and Message. */
export const OneSelected = () => <Story picked={['u-aiko']} />;

/** Three picked: chips, and Create group. */
export const SeveralSelected = () => <Story picked={['u-aiko', 'u-gracie', 'u-pri']} />;

/** Several picked, light. */
export const SeveralSelectedLight = () => <Story mode="light" picked={['u-aiko', 'u-gracie', 'u-pri']} />;

/** The search is running. */
export const Searching = () => <Story status="loading" />;

/** No one by that name. */
export const NoneFound = () => <Story query="zebra" people={[]} />;

/** Creating: the button spins and the rows wait. */
export const Creating = () => <Story picked={['u-aiko', 'u-gracie']} creating />;

/** The search failed: the error with Try again, and the picks kept. */
export const SearchError = () => <Story status="error" picked={['u-aiko']} />;
