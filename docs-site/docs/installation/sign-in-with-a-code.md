# Sign in with a code

You can sign in on a phone or another browser with a code shown by a device where you are already signed in. The signed-in device shows a QR code and eight letters, and you approve the new device there. The new device gets a session of its own, which you can sign out under **Settings → Sessions** like any other.

## On a phone

1. On the computer or browser where you are signed in, open **Settings → Sessions**.
2. In the row **Sign in on your phone**, choose **Show code**. If it asks, enter your password and choose **Show code** again. If your account uses a sign-in provider, sign in at the provider again when asked.
3. On the phone, open Semaphore Chat. In the Android app, **Scan a code** is on the first screen.
    - To type the code instead, connect to your server and choose **Type the code** on the sign-in screen, enter the eight letters, and choose **Continue**.
    - The signed-in device shows the code for 5 minutes. Under the QR code it says "Can't scan? Choose Type the code and enter:", followed by the server's address and the letters, such as `KXRT-WMPB`. **Copy code** copies the letters.
4. Point the phone at the QR code, or enter the letters. Case, spaces and dashes do not matter.
5. The signed-in device now asks **Sign in this phone?**, shows the phone's name in `Pixel 8 wants to sign in as you.`, and shows six digits, such as `482 913`. It says "Your phone should show the same number." The phone shows the same six digits and says **Now approve on your computer**.
6. Check the name and that the six digits match on both screens. On the signed-in device choose **Sign in this phone**. To stop, choose **Don't sign in**.
7. The signed-in device says **Your phone is signed in**, lists the phone under **Sessions**, and offers **Done**. The phone is signed in.

If you open the QR code with the phone's camera app on Android, the browser opens the server's page. Choose **Open in the app** to finish in the app, or **Sign in here in the browser** to use the browser.

## On an iPhone

There is no App Store app. Use Safari, or add the web app to the Home Screen ([iPhone and iPad](desktop-app.md#iphone-and-ipad)).

- **In Safari:** open your server's address and choose **Use a code** on the sign-in page. Enter the eight letters in the **Code** field and choose **Continue**. If the server uses HTTPS, you can choose **Scan a code** instead.
- **In the app on the Home Screen:** open the app, choose **Use a code**, then type the letters or choose **Scan a code** inside the app. The Home Screen app does not share Safari's sign-in, so sign in there once.
- **From the Camera app:** if you scan the QR code with the iPhone Camera app, Safari opens the server's page and says "You opened a sign-in code." and "This signs you in to the account of whoever made the code." Choose **Sign in here** to sign in in Safari. To sign in inside the Home Screen app, open the app and type the code there; the page says "Using the app on your Home Screen? Open it and type the code there."

## What to check before you approve

- **You started it.** You chose **Show code** on a device you are signed in to, and the phone you are approving is in your hand.
- **The six digits match.** Both screens show the same six digits. If they differ, or the new device shows no digits, choose **Don't sign in**.
- **Never approve a code someone else asked you to.** The signed-in device says: "Only approve a phone you're holding. Nobody from Semaphore Chat will ask you to do this." If someone asks you to show the code or approve a sign-in, choose **Don't sign in**.
- **It signs the new device in to your account.** The dialog says `Pixel 8 wants to sign in as you.` The new device shows "Signed in as" and the account's name and username when it is in. The account is the one that made the code.
- **You can take it back.** Before the new device finishes, choose **Don't sign in** or close the dialog on the signed-in device. After it finishes, sign the phone out under **Settings → Sessions**. The new device is listed there with the name shown on the dialog.

## For the server's owner

- **HTTPS and a reachable address.** Serve Semaphore Chat over HTTPS and at an address the phone can use. The QR code uses the server's public address (`PUBLIC_APP_URL`, or the public address saved on the Sign-in page); without one it uses the address open on the signed-in device. If that address is `localhost` or another loopback address, the dialog says **Your phone can't reach this address** and shows no code. On plain `http`, the browser does not offer the camera scan and the page says "This server's address isn't secure."
- **Server version.** Code sign-in is in the release after 0.18.0. Older servers do not offer it, and the apps also need a version that has the code screen.
- **The switch.** In **Admin → Sign-in** (`<server>/#/admin/sign-in`), under **Signing in with a code**, the switch **Sign in with a code** is on by default. Its description is "People can sign in on a phone by scanning a code on a device where they're already signed in." The same switch is on the desktop and Android Sign-in pages. Turn it off to stop new codes and approvals; a code already approved still has 60 seconds to finish. The public settings field is `deviceLinkSignIn`.

## If it doesn't work

The phone app says "computer" where the browser page says "other device" in the messages below.

| Message on screen | What to do |
|---|---|
| `This code has expired` (signed-in device)<br>`This code has expired. Show a new one on your computer.` (phone app) | Choose **Show a new code** on the signed-in device, or start again on the phone. |
| `This code was already used. If that wasn't you, don't approve it on your computer.` | Show a new code. If you did not scan it, choose **Don't sign in** on the signed-in device. |
| `The sign-in was refused on your computer.` | Show a new code, or choose **Use a password** on the phone. |
| `That isn't a Semaphore Chat code.` | Check the code and try again. Scan the QR code again or type the eight letters again. |
| `This code needs a newer version of the app.` | Update the app, then try again. |
| `This server doesn't allow signing in with a code.` | Sign in with your password or provider. The server's owner can turn the switch on under **Admin → Sign-in**. |
| `Wrong password` | Enter the account's password again. |
| `Too many tries. Wait a few minutes, then try again.` | Wait a few minutes, then try again. |
| `Couldn't reach the server. Trying again.` (signed-in device)<br>`Can't reach <server>. Trying again.` (phone or browser, with the server's name) | Check the connection and try again. |
| `Your phone can't reach this address` | Open the server at the address your phone uses, then choose **Show a new code**. |
| `We couldn't tell if your phone finished` | Choose **See your devices** and sign out the phone if you do not recognize it. |
| `The sign-in didn't finish. Show a new code on your computer.` | Choose **Show a new code** on the signed-in device, then try again. |
