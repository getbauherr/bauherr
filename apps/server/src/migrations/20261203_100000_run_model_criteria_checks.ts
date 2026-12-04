import { MigrateDownArgs, MigrateUpArgs, sql } from '@payloadcms/db-postgres'

export async function up({ db }: MigrateUpArgs): Promise<void> {
  await db.execute(sql`
  ALTER TABLE "stage_runs" ADD COLUMN "model" varchar;
  ALTER TABLE "stage_runs" ADD COLUMN "criteria_checks" jsonb;`)
}

export async function down({ db }: MigrateDownArgs): Promise<void> {
  await db.execute(sql`
  ALTER TABLE "stage_runs" DROP COLUMN "criteria_checks";
  ALTER TABLE "stage_runs" DROP COLUMN "model";`)
}
