# Hosting

How the Stellar testnet demo is hosted at `https://tacita.joydeeeep.com`. This describes the setup. The site is not deployed yet.

## What runs where

- One EC2 `t4g.micro` (arm64, 1 GB of memory and 1 GB of swap) in `us-east-1`, with a fixed public address. Only ports 80 and 443 are open. There is no SSH.
- Docker Compose runs four containers from `deploy/compose.yml`: `web`, `indexer`, `relayer` and `faucet`. Only `web` is reachable from outside.
- `web` is Caddy. It serves the app, gets the HTTPS certificate and passes `/v1/status`, `/v1/leaves` and `/v1/events` to the indexer, `/v1/quote` and `/v1/submit` to the relayer, and `/v1/faucet` to the faucet.
- Two ECR repositories, `tacita-services` and `tacita-web`, hold the images. An image is tagged with the full commit hash.
- `deploy/stack.yml` creates all of this in AWS, together with the deploy role, the `Tacita-Deploy` command, a traffic alarm and a monthly budget alarm.

## Deploy

A push to `master` runs `.github/workflows/deploy.yml`. A push that changes only Markdown files, `LICENSE` or `spike-notes/` is skipped.

1. It checks the repository settings and the commit. If a setting is missing, it says so and deploys nothing.
2. It builds the two arm64 images and pushes them to ECR. An image that already exists is not built again.
3. It runs `Tacita-Deploy` on the server. The server pulls both images, copies `compose.yml` out of the services image without running it, refuses settings that could reach the host, and waits until all containers are healthy. A new kind of setting in `deploy/compose.yml` must first be allowed in `deploy/stack.yml`.
4. It runs `deploy/smoke https://tacita.joydeeeep.com`.

The workflow is the only CI. It runs no tests; `scripts/check*` stay local. The site can be briefly unavailable while containers are replaced, and the relayer can take up to 90 seconds to stop.

The smoke test can also be run by hand. It needs bash, curl and jq, and retries for up to 3 minutes.

```
deploy/smoke https://tacita.joydeeeep.com
```

It checks that the page was built for that address, that the indexer and the faucet serve the pool in `deployments/testnet.json` of your checkout, and that the relayer answers a quote.

## Roll back

Run the workflow by hand with the full 40-character hash of an earlier commit on `master`:

```
gh workflow run deploy.yml --repo Jds-23/tacita --ref master -f commit=<hash>
```

In the browser this is Actions, deploy, Run workflow. An empty commit deploys the latest `master`.

- Commits without `Dockerfile`, `deploy/compose.yml` and `deploy/smoke` are refused.
- Nothing rolls back by itself. If the server reports that a version did not become healthy, or the smoke test fails, the run turns red and the server may be left on the new version. Roll back to the last good commit.
- The next push to `master` deploys `master` again, so revert the bad commit too.

If GitHub is unavailable, deploy a commit whose images are already in ECR directly:

```
aws ssm send-command --region us-east-1 --document-name Tacita-Deploy --instance-ids <InstanceId> --parameters Tag=<hash>
```

Read the result with `aws ssm get-command-invocation --region us-east-1 --command-id <CommandId> --instance-id <InstanceId>`.

## Traffic limits

- The server sends at most 20 Mbit/s. This is set at every boot, and Docker does not start without it. Incoming traffic is not limited.
- A CloudWatch alarm, `tacita-outbound-traffic`, stops the server when it sends more than 5 GB within any 6 hours. The site is then down until someone starts it. No mail is sent.

To restart after such a stop, wait until 6 hours after the stop and check that the alarm is no longer in `ALARM`:

```
aws cloudwatch describe-alarms --region us-east-1 --alarm-names tacita-outbound-traffic \
  --query 'MetricAlarms[0].StateValue' --output text
aws ec2 start-instances --region us-east-1 --instance-ids <InstanceId>
```

The address, keys and data stay, and the containers start by themselves. If you start it earlier, the old traffic still counts: the alarm can stop the server again, or stay in `ALARM` and not stop it a second time.

## Repository settings

| Name | Kind | Value |
|---|---|---|
| `AWS_ROLE_ARN` | secret | stack output `DeployRoleArn` |
| `AWS_REGION` | variable | `us-east-1` |
| `AWS_INSTANCE_ID` | variable | stack output `InstanceId` |
| `SITE_HOST` | variable | `tacita.joydeeeep.com` |

`AWS_ROLE_ARN` is a secret because it holds the AWS account id, which would otherwise show in public logs.

The deploy role trusts only the `master` branch of this repository, identified by its name and by GitHub's permanent owner and repository ids. A fork or a renamed copy must change the stack parameters `GitHubRepository`, `GitHubOwnerId` and `GitHubRepositoryId`.

## First-time setup

You need the AWS CLI with rights to create the stack, and `gh` with admin rights on the repository. Run the commands from the repository root.

1. Create the role that lets CloudWatch stop a server. This is needed once per AWS account. If it says that the role name has been taken, the role is already there.

   ```
   aws iam create-service-linked-role --aws-service-name events.amazonaws.com
   ```

2. Create the stack. It waits for the server's first boot. The budget alarm writes to the address you give; do not commit it.

   ```
   aws cloudformation deploy --region us-east-1 --stack-name tacita \
     --template-file deploy/stack.yml --capabilities CAPABILITY_IAM \
     --parameter-overrides BudgetEmail="$BUDGET_EMAIL"
   ```

   An AWS account can hold only one identity provider for GitHub Actions. If yours already has one, creating the stack fails until the template uses it.

3. Read the outputs.

   ```
   aws cloudformation describe-stacks --region us-east-1 --stack-name tacita \
     --query 'Stacks[0].Outputs'
   ```

4. Add a DNS `A` record for `tacita.joydeeeep.com` with the value of `PublicIp`. Turn proxying off ("DNS only" in Cloudflare). Caddy needs the name to reach the server to get its certificate.

5. Set the repository settings.

   ```
   aws cloudformation describe-stacks --region us-east-1 --stack-name tacita \
     --query "Stacks[0].Outputs[?OutputKey=='DeployRoleArn'].OutputValue" --output text |
     gh secret set AWS_ROLE_ARN --repo Jds-23/tacita
   gh variable set AWS_REGION --repo Jds-23/tacita --body us-east-1
   gh variable set AWS_INSTANCE_ID --repo Jds-23/tacita --body <InstanceId>
   gh variable set SITE_HOST --repo Jds-23/tacita --body tacita.joydeeeep.com
   ```

6. Push to `master`. If the code is already there, run the workflow by hand with an empty commit.

## State and keys

Everything lives in Docker volumes on the server's disk.

| Volume | Holds |
|---|---|
| `relayer-data` | relayer key and address, submission journal, sponsorship count |
| `faucet-data` | faucet key, deposit journal |
| `indexer-data` | indexer database |
| `caddy-data`, `caddy-config` | certificate and Caddy state |

The keys are created on the server, funded through friendbot and never leave it. They are not in the repository, the images or GitHub.

There is no backup. A new server starts with new keys and empty journals. A stack change that replaces the server keeps the old one, still running and billed, so that its disk is not lost. Terminate it by hand, then update `AWS_INSTANCE_ID` and deploy again.

## Logs

Open a shell through SSM. The AWS CLI needs the Session Manager plugin for this.

```
aws ssm start-session --region us-east-1 --target <InstanceId>
```

Then on the server:

```
sudo -i
cd /opt/tacita
docker compose ps
docker compose logs --tail 100 relayer
```

The services are `web`, `indexer`, `relayer` and `faucet`. Each keeps at most 15 MB of logs, and a deploy that replaces a container drops its old log. The output of a deploy is in the workflow run.

## Cost

About $11 a month. This is an estimate from list prices in `us-east-1`, not a measured bill.

| Item | A month |
|---|---|
| `t4g.micro`, on demand | $6.10 |
| Public IPv4 address | $3.65 |
| 16 GB gp3 disk | $1.30 |
| Image storage | under $0.50 |

The budget is $15 a month. It sends mail when spending passes $12 or is forecast to pass $15, not counting credits. It does not stop anything.

Outgoing traffic costs $0.09 per GB after the first 100 GB a month, which the whole AWS account shares. Traffic held just under the alarm for a whole month would be about 610 GB, or $46.

## Known limits

- One server, no standby. If it stops, the site is down.
- Each visitor has their own limits, counted by IPv4 address or IPv6 /64 network. Caddy passes the address to the services, which keep it only in memory, as a keyed hash. People behind one shared address share its limits, and someone with many addresses can still reach the totals for everyone.
- The server has little memory and does not burst beyond its CPU credits.
- No monitoring or alerts apart from the budget and the traffic alarm.
- Keys and journals are not backed up.
- It depends on public RPC servers and friendbot, and on testnet keeping the deployed contracts.

## Teardown

```
aws cloudformation delete-stack --region us-east-1 --stack-name tacita
```

This deletes the server with its disk, the public address and both image repositories with their images. Check that it finished, and terminate any server kept by an earlier replacement. Then delete the DNS record: it would otherwise point at an address that is no longer yours. Billing continues for anything left behind.
