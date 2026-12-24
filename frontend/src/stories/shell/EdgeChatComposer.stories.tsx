/**
 * The composer's mention list with many matches, driven through the real field.
 */
import React from 'react';
import { defineScreen, type LadleStoryComponent } from '../fixtures/screenStory';
import {
  edgeChatScenario,
  edgeChatManyMembersScenario,
  chatHandlers,
  channelPath,
  mentionsChannel,
  useDriver,
  composerTextarea,
  typeInto,
  wait,
  type DriverStep,
} from '../fixtures/edge/chat';
import type { Channel } from '../../types/channel.type';

const Drive: React.FC<{ steps: DriverStep[] }> = ({ steps }) => {
  useDriver(steps);
  return null;
};

function story(channel: Channel, steps: DriverStep[], scenario = edgeChatScenario): LadleStoryComponent {
  return defineScreen(scenario, channelPath(channel), { extraHandlers: chatHandlers(scenario), overlay: <Drive steps={steps} /> });
}

/**
 * "@a" typed with 61 community members, 50+ of whom match (the dropdown caps
 * at 10: specials + 8 users). NOTE: at this member count channel screens
 * throw a React "Maximum update depth exceeded" page error (see report).
 */
export const MentionDropdownManyMatches = story(
  mentionsChannel,
  [() => !!composerTextarea(), wait(400), () => typeInto(composerTextarea()!, 'hey @a')],
  edgeChatManyMembersScenario,
);
