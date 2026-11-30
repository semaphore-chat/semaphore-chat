/**
 * Create a community (`/community/create`, #848 C4, U3a): one short form on the single-column template, as the
 * classic page (a name and a description; the picture and banner are set afterwards in its Overview). On success it
 * opens the new community; Cancel goes back. The dock's "All communities" sheet links here; without the instance's
 * `CREATE_COMMUNITY` the screen says so instead of a form the server would refuse.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, SingleColumn, Skeleton, Stack, Text, TextField } from '../../../kit';
import {
  COMMUNITY_DESCRIPTION_MAX,
  COMMUNITY_NAME_MAX,
  communityDescriptionError,
  communityNameError,
  useCreateCommunity,
  useCreateCommunityPermission,
} from '../../../data/communitySettings';
import { logger } from '../../../utils/logger';
import type { BareScreen, LoungeScreenProps } from '../screen';
import { previousPathname } from '../../routeMemory';

const TITLE = 'Create a community';

function CreateCommunityBody(_props: LoungeScreenProps): JSX.Element {
  const navigate = useNavigate();
  const { allowed, ready } = useCreateCommunityPermission();
  const { create, creating } = useCreateCommunity();
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  // Errors show once the user tried to create (or left the name with something in it): not on an empty first look.
  const [touched, setTouched] = useState(false);
  const [failed, setFailed] = useState(false);
  const nameError = touched ? communityNameError(name) : null;
  const descriptionError = communityDescriptionError(description);

  const back = () => {
    // A screen of this app came before (the route memory): back to it. A link opened on its own goes home.
    if (previousPathname() !== null) void navigate(-1);
    else void navigate('/', { replace: true });
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setTouched(true);
    if (communityNameError(name) !== null || descriptionError !== null) return;
    setFailed(false);
    try {
      const id = await create({ name, description });
      void navigate(`/community/${id}`, { replace: true });
    } catch (error) {
      logger.error('Failed to create a community:', error);
      setFailed(true);
    }
  };

  if (!ready) {
    return (
      <SingleColumn title={TITLE}>
        <div role="status" aria-label="Loading">
          <Skeleton shape="text" lines={3} />
        </div>
      </SingleColumn>
    );
  }
  if (!allowed) {
    return (
      <SingleColumn title={TITLE}>
        <Stack gap="lg">
          <Text tone="secondary">You can&apos;t create communities on this server. Ask an admin if you need one.</Text>
          <Button variant="primary" onClick={back}>
            Go back
          </Button>
        </Stack>
      </SingleColumn>
    );
  }
  return (
    <SingleColumn title={TITLE} lead="Your community is where you and your friends talk, hang out and play. You can change all of this later.">
      <form onSubmit={(event) => void submit(event)} noValidate>
        <Stack gap="lg">
          <TextField
            label="Community name"
            value={name}
            onChange={(value) => {
              setFailed(false);
              setName(value);
            }}
            onBlur={() => setTouched(name.trim() !== '' || touched)}
            error={nameError ?? undefined}
            maxLength={COMMUNITY_NAME_MAX}
            required
            disabled={creating}
            name="community-name"
            autoComplete="off"
          />
          <TextField
            label="Description"
            value={description}
            onChange={setDescription}
            helper={`Optional. ${description.length}/${COMMUNITY_DESCRIPTION_MAX}`}
            error={descriptionError ?? undefined}
            maxLength={COMMUNITY_DESCRIPTION_MAX}
            multiline
            rows={3}
            disabled={creating}
          />
          {failed && <Alert severity="danger">Couldn&apos;t create the community. Try again.</Alert>}
          <Stack gap="sm" direction="row" wrap>
            <Button variant="ghost" onClick={back} disabled={creating}>
              Cancel
            </Button>
            <Button variant="primary" type="submit" loading={creating}>
              Create community
            </Button>
          </Stack>
        </Stack>
      </form>
    </SingleColumn>
  );
}

const createCommunityScreen: BareScreen = {
  template: 'bare',
  Body: CreateCommunityBody,
  useTitle: () => TITLE,
};

export default createCommunityScreen;
