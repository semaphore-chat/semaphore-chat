/**
 * The "New message" people picker (C4 I1b) a Sheet over the inbox: a search field, the people it finds as rows with
 * a checkbox (pick one for a direct message, several for a group, as Discord), the picked people as removable chips
 * above the results, and one primary button, "Message" for one person and "Create group" for two or more.
 *
 * `NewDmSheet` is the view (closed props, stories); `NewDmSheetConnected` reads `data/inbox` (`useNewDm`), keeps the
 * selection, and on success closes and opens the conversation (`/direct-messages/:id`, the old shell's route until
 * I2b). A failed create keeps the selection and says so in a toast.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  Alert,
  Avatar,
  Button,
  Checkbox,
  Icon,
  ListRow,
  Sheet,
  Skeleton,
  Stack,
  Text,
  TextField,
  personColour,
  useListFocus,
  useToasts,
  type SheetCloseReason,
} from '../../../../kit';
import { dmConversationPath, useNewDm, type DmPerson, type NewDmSearchStatus } from '../../../../data/inbox';
import { newDmActionLabel, NEW_DM_TITLE } from './inboxModel';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { getHttpStatus } from '../../../../utils/httpError';

function PersonAvatar({ person }: { person: DmPerson }) {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return <Avatar decorative name={person.name} src={blobUrl ?? undefined} colour={personColour(person.id)} size="sm" />;
}

export interface NewDmSheetProps {
  open: boolean;
  onClose(reason: SheetCloseReason): void;
  query: string;
  onQueryChange(value: string): void;
  status: NewDmSearchStatus;
  /** The search's people, you left out. */
  people: readonly DmPerson[];
  /** The picked people, in the order picked. */
  selected: readonly DmPerson[];
  onToggle(person: DmPerson): void;
  onRetry(): void;
  /** The create call is in flight: the button spins and the picking waits. */
  creating: boolean;
  onCreate(): void;
}

function Results({ status, people, selected, onToggle, onRetry, creating, query }: Pick<NewDmSheetProps, 'status' | 'people' | 'selected' | 'onToggle' | 'onRetry' | 'creating' | 'query'>): JSX.Element {
  const rows = useMemo(() => people.map((person) => ({ id: person.id, label: person.name, disabled: creating })), [people, creating]);
  // A row is a button: its own click (Enter and Space are clicks) toggles, so the list has no `onSelect` (it would toggle twice).
  const list = useListFocus({ rows, selected: null });
  const picked = useMemo(() => new Set(selected.map((person) => person.id)), [selected]);

  if (status === 'idle') {
    return (
      <Text tone="secondary" as="p">
        Search for a person by name. Pick several to start a group.
      </Text>
    );
  }
  if (status === 'loading') {
    return (
      <div role="status" aria-label="Searching">
        <Stack gap="xs">
          {Array.from({ length: 4 }, (_, index) => (
            <Skeleton key={index} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  }
  if (status === 'error') {
    return (
      <Alert severity="danger" title="Couldn't search for people" action={{ label: 'Try again', onClick: onRetry }}>
        Check your connection and try again.
      </Alert>
    );
  }
  if (people.length === 0) {
    return (
      <Text tone="secondary" as="p">{`No one called “${query.trim()}”`}</Text>
    );
  }
  return (
    <div {...list.listProps}>
      {people.map((person) => (
        <ListRow
          key={person.id}
          size="lg"
          primary={person.name}
          secondary={`@${person.username}`}
          leading={<PersonAvatar person={person} />}
          trailing={
            <Checkbox
              checked={picked.has(person.id)}
              onChange={() => onToggle(person)}
              label={`Select ${person.name}`}
              labelHidden
              disabled={creating}
            />
          }
          trailingLabel={picked.has(person.id) ? 'selected' : undefined}
          disabled={creating}
          onClick={() => onToggle(person)}
          focus={list.rowFocus(person.id)}
        />
      ))}
    </div>
  );
}

export function NewDmSheet({ open, onClose, query, onQueryChange, selected, creating, onCreate, onToggle, ...results }: NewDmSheetProps): JSX.Element {
  const count = selected.length;
  const fieldRef = useRef<HTMLInputElement>(null);
  const chipRefs = useRef(new Map<string, HTMLButtonElement>());
  // Where focus goes once the removal has re-rendered the chips: the next chip's id, null for the search field,
  // undefined when nothing was removed through a chip (a row toggled).
  const focusAfterRemoval = useRef<string | null | undefined>(undefined);

  useEffect(() => {
    const target = focusAfterRemoval.current;
    if (target === undefined) return;
    focusAfterRemoval.current = undefined;
    (target === null ? fieldRef.current : chipRefs.current.get(target))?.focus();
  }, [selected]);

  const remove = (person: DmPerson) => {
    const index = selected.findIndex((picked) => picked.id === person.id);
    if (index !== -1) focusAfterRemoval.current = selected[index + 1]?.id ?? selected[index - 1]?.id ?? null;
    onToggle(person);
  };

  return (
    <Sheet
      open={open}
      onClose={onClose}
      title={NEW_DM_TITLE}
      top={
        <Stack gap="md">
          <TextField
            label="Find people"
            labelHidden
            type="search"
            shape="round"
            startIcon="Search"
            placeholder="Find people"
            value={query}
            onChange={onQueryChange}
            autoComplete="off"
            ref={fieldRef}
          />
          {count > 0 && (
            <div role="group" aria-label="Selected people">
              <Stack gap="xs" align="start">
                {selected.map((person) => (
                  <Button
                    key={person.id}
                    ref={(element) => {
                      if (element === null) chipRefs.current.delete(person.id);
                      else chipRefs.current.set(person.id, element);
                    }}
                    variant="soft"
                    size="sm"
                    startIcon={<Icon name="X" size="xs" label="Remove" />}
                    onClick={() => remove(person)}
                    disabled={creating}
                  >
                    {person.name}
                  </Button>
                ))}
              </Stack>
            </div>
          )}
        </Stack>
      }
      actions={
        <Button variant="primary" disabled={count === 0} loading={creating} onClick={onCreate}>
          {newDmActionLabel(count)}
        </Button>
      }
    >
      <Results {...results} query={query} selected={selected} onToggle={onToggle} creating={creating} />
    </Sheet>
  );
}

export interface NewDmSheetConnectedProps {
  open: boolean;
  onClose(reason: SheetCloseReason): void;
}

export function NewDmSheetConnected({ open, onClose }: NewDmSheetConnectedProps): JSX.Element {
  const { text, setText, status, people, retry, create, isCreating } = useNewDm();
  const navigate = useNavigate();
  const toasts = useToasts();
  const [selected, setSelected] = useState<DmPerson[]>([]);

  // A closed sheet forgets its search and its picks, however it was closed.
  useEffect(() => {
    if (open) return;
    setText('');
    setSelected([]);
  }, [open, setText]);

  const onToggle = useCallback((person: DmPerson) => {
    setSelected((current) => (current.some((p) => p.id === person.id) ? current.filter((p) => p.id !== person.id) : [...current, person]));
  }, []);

  const onCreate = useCallback(() => {
    if (selected.length === 0 || isCreating) return;
    create(selected.map((person) => person.id)).then(
      (id) => {
        onClose('button');
        navigate(dmConversationPath(id));
      },
      (error: unknown) => {
        // The selection stays, so the same press tries again.
        if (getHttpStatus(error) === 403) {
          const message = typeof error === 'object' && error !== null && 'message' in error ? error.message : undefined;
          const serverMessage = typeof message === 'string' ? message : '';
          toasts.show({
            id: 'new-dm-failed',
            tone: 'danger',
            message: serverMessage !== '' ? serverMessage : "You can't start a conversation with them",
          });
          return;
        }
        toasts.show({ id: 'new-dm-failed', tone: 'danger', message: "Couldn't start the conversation. Try again." });
      },
    );
  }, [selected, isCreating, create, onClose, navigate, toasts]);

  return (
    <NewDmSheet
      open={open}
      onClose={onClose}
      query={text}
      onQueryChange={setText}
      status={status}
      people={people}
      selected={selected}
      onToggle={onToggle}
      onRetry={retry}
      creating={isCreating}
      onCreate={onCreate}
    />
  );
}
