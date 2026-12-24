/**
 * The call dock under the chat composer on a phone with the keyboard up.
 */
import { TypeIntoTextareaOnMount } from '../fixtures/interactions';
import {
  channelVoiceState,
  createMediaRoom,
  defineEdgeScreen,
  edgeCommunity,
  edgeGeneral,
  edgeVoiceChannel,
  edgeVoiceScenario,
  others,
  withChannelPresence,
  type VoicePersona,
} from '../fixtures/edge/voice';

const scenario = edgeVoiceScenario;
const busyCrew: VoicePersona[] = [{ user: scenario.me }, ...others(scenario, 3).map((user, i) => ({ user, speaking: i === 0 }))];
const draft = 'running 5 min late to standup\nstill in the other call\ncan someone share the board?\nthanks 🙏';

/** Connected to voice, a 4-line draft in #general, at the short "keyboard up" viewport (id contains "keyboard"). */
export const VoiceBarWithComposerKeyboard = defineEdgeScreen(withChannelPresence(scenario, edgeVoiceChannel.id, busyCrew), {
  path: `/community/${edgeCommunity.id}/channel/${edgeGeneral.id}`,
  voiceState: channelVoiceState(edgeVoiceChannel),
  room: createMediaRoom(busyCrew[0], busyCrew.slice(1)),
  overlay: <TypeIntoTextareaOnMount text={draft} />,
});
