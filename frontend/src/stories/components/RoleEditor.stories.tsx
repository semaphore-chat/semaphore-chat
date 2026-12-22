/**
 * The role editor's permission checkboxes, including the channel-permission
 * actions (attach files, speak, video, screen share, manage channel
 * permissions, manage webhooks).
 */
import { http, HttpResponse } from 'msw';
import RoleEditor from '../../components/Community/RoleEditor';
import RoleManagement from '../../components/Community/RoleManagement';
import { useDriver, wait, type DriverStep } from '../fixtures/edge/chat';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario, primaryCommunity } from '../fixtures/scenarios';
import { roleEditorProps } from '../fixtures/roleEditor';
import { MEMBER_ACTIONS, makeRole } from '../fixtures/edge/voice';

export const NewRole = defineComponent(bigCommunityScenario, () => (
  <RoleEditor {...roleEditorProps({ communityId: primaryCommunity.id })} />
), { maxWidth: 720 });

export const DefaultMember = defineComponent(bigCommunityScenario, () => (
  <RoleEditor {...roleEditorProps({ communityId: primaryCommunity.id, preset: 'member' })} />
), { maxWidth: 720 });

export const AllPermissions = defineComponent(bigCommunityScenario, () => (
  <RoleEditor {...roleEditorProps({ communityId: primaryCommunity.id, preset: 'all' })} />
), { maxWidth: 720 });

export const LongRoleName = defineComponent(bigCommunityScenario, () => (
  <RoleEditor
    {...roleEditorProps({
      communityId: primaryCommunity.id,
      preset: 'member',
      name: 'Senior Release Coordination and Announcements Team for the Desktop App',
    })}
  />
), { maxWidth: 720 });

export const Phone = defineComponent(bigCommunityScenario, () => (
  <RoleEditor {...roleEditorProps({ communityId: primaryCommunity.id, preset: 'member' })} />
), { maxWidth: false });
Phone.meta = { viewports: ['phone'] };

const press = (find: () => Element | null | undefined): DriverStep => () => {
  const element = find();
  if (element instanceof HTMLElement) element.click();
  return !!element;
};

function SaveFirstRole(): null {
  useDriver([
    press(() => document.querySelector('[data-testid="EditIcon"]')?.closest('button')),
    wait(300),
    press(() => Array.from(document.querySelectorAll('button')).find((button) => button.textContent === 'Update Role')),
    wait(400),
  ]);
  return null;
}

/** The role list after saving a role another admin changed meanwhile: the server kept both. */
export const SaveMerged = defineComponent(
  bigCommunityScenario,
  () => (
    <>
      <RoleManagement communityId={primaryCommunity.id} />
      <SaveFirstRole />
    </>
  ),
  {
    maxWidth: 900,
    extraHandlers: [
      http.put('/api/roles/community/:communityId/:roleId', async ({ request }) => {
        const body = (await request.json()) as { actions: string[] };
        return HttpResponse.json({ ...makeRole(primaryCommunity.id, 'Member', MEMBER_ACTIONS, 100), actions: [...body.actions, 'KICK_USER'] });
      }),
    ],
  },
);
