/** The profile of someone with a right-to-left name. */
import { defineNavScreen, navBase, withExtraUsers, makeOddUsers } from '../fixtures/edge/nav';

const arabic = makeOddUsers()[2];

/** RTL (Arabic) name + RTL status + mixed bio. */
export const RtlUser = defineNavScreen(
  withExtraUsers(navBase(), [{ ...arabic, bio: 'مرحبا! أنا مطورة واجهات. I build UIs and test RTL layouts. שלום!' }]),
  `/profile/${arabic.id}`,
);
