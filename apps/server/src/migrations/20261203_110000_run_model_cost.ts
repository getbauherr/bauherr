import { MigrateDownArgs, MigrateUpArgs, sql } from '@payloadcms/db-postgres'

export async function up({ db }: MigrateUpArgs): Promise<void> {
  await db.execute(sql`
  CREATE TABLE IF NOT EXISTS "run_model_cost" (
  	"id" serial PRIMARY KEY NOT NULL,
  	"workspace_id" integer,
  	"run_id" integer NOT NULL,
  	"model" varchar NOT NULL,
  	"connection" varchar,
  	"day" varchar NOT NULL,
  	"requests" numeric DEFAULT 0 NOT NULL,
  	"failed" numeric DEFAULT 0 NOT NULL,
  	"cost" numeric,
  	"input_tokens" numeric DEFAULT 0 NOT NULL,
  	"output_tokens" numeric DEFAULT 0 NOT NULL,
  	"updated_at" timestamp(3) with time zone DEFAULT now() NOT NULL,
  	"created_at" timestamp(3) with time zone DEFAULT now() NOT NULL
  );
  ALTER TABLE "run_model_cost" ADD CONSTRAINT "run_model_cost_workspace_id_workspaces_id_fk"
    FOREIGN KEY ("workspace_id") REFERENCES "public"."workspaces"("id") ON DELETE cascade ON UPDATE no action;
  ALTER TABLE "run_model_cost" ADD CONSTRAINT "run_model_cost_run_id_stage_runs_id_fk"
    FOREIGN KEY ("run_id") REFERENCES "public"."stage_runs"("id") ON DELETE cascade ON UPDATE no action;
  CREATE INDEX "run_model_cost_workspace_idx" ON "run_model_cost" USING btree ("workspace_id");
  CREATE INDEX "run_model_cost_run_idx" ON "run_model_cost" USING btree ("run_id");
  CREATE INDEX "run_model_cost_day_idx" ON "run_model_cost" USING btree ("day");
  CREATE INDEX "run_model_cost_updated_at_idx" ON "run_model_cost" USING btree ("updated_at");
  CREATE INDEX "run_model_cost_created_at_idx" ON "run_model_cost" USING btree ("created_at");
  ALTER TABLE "payload_locked_documents_rels" ADD COLUMN "run_model_cost_id" integer;
  ALTER TABLE "payload_locked_documents_rels" ADD CONSTRAINT "payload_locked_documents_rels_run_model_cost_fk"
    FOREIGN KEY ("run_model_cost_id") REFERENCES "public"."run_model_cost"("id") ON DELETE cascade ON UPDATE no action;
  CREATE INDEX "payload_locked_documents_rels_run_model_cost_id_idx" ON "payload_locked_documents_rels"
    USING btree ("run_model_cost_id");`)
}

export async function down({ db }: MigrateDownArgs): Promise<void> {
  await db.execute(sql`
  ALTER TABLE "payload_locked_documents_rels" DROP COLUMN IF EXISTS "run_model_cost_id";
  DROP TABLE IF EXISTS "run_model_cost" CASCADE;`)
}
