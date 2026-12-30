# Set up Varial for the demo

Varial (formerly Freighter) is the browser wallet that pays the deposit. Use a new Chrome profile and a throwaway wallet. Never import a wallet that holds real funds.

## Install

Pick one:

- **Chrome Web Store:** open [varialwallet.com](https://www.varialwallet.com) and follow its link to the store.
- **Tested build:** download `build-5.54.0.zip` from the [official release](https://github.com/stellar/freighter/releases/tag/5.54.0) and unzip it. In `chrome://extensions`, turn on **Developer mode**, click **Load unpacked** and pick the folder. The zip has SHA-256 `5c3d16c34ea1855543bcd9b2fbd243e413c1d16af51c7acefd78ac4cef1f6d84`.

## Prepare the wallet

1. In the welcome tab, click **Create new wallet**. Choose a password with at least one capital letter, accept the terms and click **Confirm**.
2. Click **Do this later** to skip the recovery phrase. This is fine only for a throwaway wallet.
3. Open Varial. Click **Account 1**, then the gear, then **Network**. Change the current network from **Main Net** to **Test Net**.
4. Go back to the home screen and click **Fund with Friendbot**. Reload if the balance still shows zero.

## Deposit

1. Open the Tacita page, create a Tacita wallet, open **Shield**, pick **Public** and press **Use a Varial account**. Click **Connect** in the Varial window. It must say **Test Net**.
2. Pick **XLM**, continue and enter `20`.
3. Click **Review**, then **Sign in Varial**, then **Confirm** in the Varial window.
4. Wait for **Deposited 20 XLM**. Now pick **Swap**.

Do the setup and the first connection before you record. Varial remembers the site.

## If something goes wrong

| The page says | Do this |
|---|---|
| Varial is on another network | Switch Varial to Test Net, then try again |
| The request was declined in Varial, or its window was closed | Click the button again and confirm. If Varial is locked, its window asks for the password first |
| This Stellar account cannot hold XLM yet | Fund the wallet with Friendbot |
| Varial was not found in this browser | Install it in this Chrome profile, then reload the page |

## What was tested

On 25 December 2026, version 5.54.0 from the official release ran in headless Playwright Chromium against the production build of the page. The Web Store version and a manual install in regular Chrome were not tested. These transactions are on the pool we used before the current one; the Varial deposit has not been repeated on the current pool.

| Step | Transaction |
|---|---|
| Deposit 20 XLM | `1ebf84150618d8f77827357e4a981bad84b707cd728ce6e8fa330a66fa3e0917` |
| Swap 5 XLM into TUSDC | `132034f2b14e76d204a04dd9e4318372c3d2536849742c127e5456a694056bc2` |
| Deposit 1 XLM | `0e3132643da5dd83728fd14cc467d23aeab543b185523529e8a18feab79e6cca` |
