/**
 * Which DMs a clip can't go to (#1576): those this device knows to be encrypted or turning so.
 *
 * Headless: no UI imports.
 */
import { useE2eeView } from '../e2eeDevices';
import { encryptedChat } from './encryptionModel';

export function useEncryptedChats(): (chat: string) => boolean {
  const chats = useE2eeView().chats;
  return (chat) => encryptedChat(chats[chat]);
}
