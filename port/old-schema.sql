--
-- PostgreSQL database dump
--

\restrict JJPIhk0ZeOSHvSCdjdzZVdAafwAW9dpIsqAZApXJbwe5lMdxV1lVnNaqvp1YdCt

-- Dumped from database version 17.8 (Debian 17.8-1.pgdg13+1)
-- Dumped by pg_dump version 17.8 (Debian 17.8-1.pgdg13+1)

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET transaction_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Name: enum_agent_sessions_end_reason; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_agent_sessions_end_reason AS ENUM (
    'disconnect',
    'timeout',
    'replaced'
);


--
-- Name: enum_bauherren_assignments_scope; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_bauherren_assignments_scope AS ENUM (
    'workspace',
    'products'
);


--
-- Name: enum_bauherren_role; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_bauherren_role AS ENUM (
    'admin',
    'bauherr',
    'product-owner'
);


--
-- Name: enum_connections_kind; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_connections_kind AS ENUM (
    'github',
    'gitlab',
    'llm-provider'
);


--
-- Name: enum_connections_provider; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_connections_provider AS ENUM (
    'anthropic',
    'openai',
    'gemini',
    'greenpt',
    'mistral',
    'bedrock',
    'vertex',
    'foundry',
    'anthropic-compatible',
    'openai-compatible',
    'bedrock-iam',
    'foundry-entra',
    'bedrock-ambient',
    'vertex-ambient',
    'foundry-ambient'
);


--
-- Name: enum_knowledge_chunks_layer; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_knowledge_chunks_layer AS ENUM (
    'workspace',
    'product'
);


--
-- Name: enum_payload_jobs_log_state; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_payload_jobs_log_state AS ENUM (
    'failed',
    'succeeded'
);


--
-- Name: enum_payload_jobs_log_task_slug; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_payload_jobs_log_task_slug AS ENUM (
    'inline',
    'reclaim-jobs',
    'resync-knowledge',
    'watch-gateway',
    'refresh-prices',
    'purge-workspaces',
    'expire-runs',
    'sync-mirror',
    'mirror-item',
    'intake-sweep',
    'check-readiness',
    'advance-releases',
    'run-agent',
    'measure-cost',
    'prune-request-logs'
);


--
-- Name: enum_payload_jobs_task_slug; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_payload_jobs_task_slug AS ENUM (
    'inline',
    'reclaim-jobs',
    'resync-knowledge',
    'watch-gateway',
    'refresh-prices',
    'purge-workspaces',
    'expire-runs',
    'sync-mirror',
    'mirror-item',
    'intake-sweep',
    'check-readiness',
    'advance-releases',
    'run-agent',
    'measure-cost',
    'prune-request-logs'
);


--
-- Name: enum_workspaces_budget_unit; Type: TYPE; Schema: public; Owner: -
--

CREATE TYPE public.enum_workspaces_budget_unit AS ENUM (
    'usd',
    'tokens'
);


SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: agent_keys; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.agent_keys (
    id integer NOT NULL,
    owner_id integer NOT NULL,
    label character varying NOT NULL,
    key_hash character varying NOT NULL,
    prefix character varying NOT NULL,
    last_used_at timestamp(3) with time zone,
    revoked_at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    workspace_id integer NOT NULL
);


--
-- Name: agent_keys_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.agent_keys_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: agent_keys_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.agent_keys_id_seq OWNED BY public.agent_keys.id;


--
-- Name: agent_sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.agent_sessions (
    id integer NOT NULL,
    workspace_id integer,
    public_id character varying NOT NULL,
    owner_id integer,
    agent_key_id integer,
    role character varying NOT NULL,
    label character varying,
    client_key character varying,
    client_name character varying,
    client_version character varying,
    provider character varying,
    model character varying,
    connected_at timestamp(3) with time zone,
    last_seen_at timestamp(3) with time zone,
    disconnected_at timestamp(3) with time zone,
    end_reason public.enum_agent_sessions_end_reason,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    capacity numeric DEFAULT 1 NOT NULL,
    client_session character varying
);


--
-- Name: agent_sessions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.agent_sessions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: agent_sessions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.agent_sessions_id_seq OWNED BY public.agent_sessions.id;


--
-- Name: attachments; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.attachments (
    id integer NOT NULL,
    workspace_id integer,
    record_id integer NOT NULL,
    run_id integer NOT NULL,
    stage character varying NOT NULL,
    kind character varying NOT NULL,
    caption character varying NOT NULL,
    content_type character varying NOT NULL,
    byte_size numeric,
    sha256 character varying,
    content character varying,
    token_hash character varying NOT NULL,
    lease_hash character varying NOT NULL,
    expires_at timestamp(3) with time zone NOT NULL,
    criterion character varying,
    proof_sha character varying,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    screen character varying,
    width numeric
);


--
-- Name: attachments_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.attachments_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: attachments_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.attachments_id_seq OWNED BY public.attachments.id;


--
-- Name: bauherren; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.bauherren (
    id integer NOT NULL,
    role public.enum_bauherren_role DEFAULT 'bauherr'::public.enum_bauherren_role NOT NULL,
    github_login character varying,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    enable_a_p_i_key boolean,
    api_key character varying,
    api_key_index character varying,
    email character varying NOT NULL,
    reset_password_token character varying,
    reset_password_expiration timestamp(3) with time zone,
    salt character varying,
    hash character varying,
    reset_password_requested_at timestamp(3) with time zone,
    login_attempts numeric DEFAULT 0,
    lock_until timestamp(3) with time zone,
    oidc_subject character varying,
    oidc_synced timestamp(3) with time zone,
    session_version numeric DEFAULT 0,
    ui_prefs jsonb
);


--
-- Name: bauherren_assignments; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.bauherren_assignments (
    _order integer NOT NULL,
    _parent_id integer NOT NULL,
    id character varying NOT NULL,
    workspace_id integer NOT NULL,
    scope public.enum_bauherren_assignments_scope NOT NULL
);


--
-- Name: bauherren_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.bauherren_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: bauherren_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.bauherren_id_seq OWNED BY public.bauherren.id;


--
-- Name: bauherren_rels; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.bauherren_rels (
    id integer NOT NULL,
    "order" integer,
    parent_id integer NOT NULL,
    path character varying NOT NULL,
    products_id integer
);


--
-- Name: bauherren_rels_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.bauherren_rels_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: bauherren_rels_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.bauherren_rels_id_seq OWNED BY public.bauherren_rels.id;


--
-- Name: bauherren_sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.bauherren_sessions (
    _order integer NOT NULL,
    _parent_id integer NOT NULL,
    id character varying NOT NULL,
    created_at timestamp(3) with time zone,
    expires_at timestamp(3) with time zone NOT NULL
);


--
-- Name: bauherren_tenants; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.bauherren_tenants (
    _order integer NOT NULL,
    _parent_id integer NOT NULL,
    id character varying NOT NULL,
    tenant_id integer NOT NULL
);


--
-- Name: connections; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.connections (
    id integer NOT NULL,
    workspace_id integer,
    name character varying NOT NULL,
    kind public.enum_connections_kind NOT NULL,
    config jsonb,
    secret character varying,
    capabilities jsonb,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    provider public.enum_connections_provider DEFAULT 'anthropic'::public.enum_connections_provider,
    base_url character varying,
    aws_region character varying,
    vertex_project character varying,
    vertex_region character varying,
    azure_resource character varying,
    azure_tenant character varying,
    azure_client character varying,
    slug character varying,
    webhook_secret character varying,
    webhook_delivered_at timestamp(3) with time zone,
    forge_limits jsonb
);


--
-- Name: connections_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.connections_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: connections_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.connections_id_seq OWNED BY public.connections.id;


--
-- Name: conversation_files; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.conversation_files (
    id integer NOT NULL,
    workspace_id integer,
    conversation_id integer NOT NULL,
    message_id integer,
    name character varying NOT NULL,
    content_type character varying NOT NULL,
    byte_size numeric NOT NULL,
    content character varying,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: conversation_files_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.conversation_files_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: conversation_files_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.conversation_files_id_seq OWNED BY public.conversation_files.id;


--
-- Name: conversation_messages; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.conversation_messages (
    id integer NOT NULL,
    workspace_id integer,
    conversation_id integer NOT NULL,
    role character varying NOT NULL,
    text character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: conversation_messages_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.conversation_messages_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: conversation_messages_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.conversation_messages_id_seq OWNED BY public.conversation_messages.id;


--
-- Name: conversations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.conversations (
    id integer NOT NULL,
    workspace_id integer,
    title character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    record_id integer
);


--
-- Name: conversations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.conversations_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: conversations_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.conversations_id_seq OWNED BY public.conversations.id;


--
-- Name: events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events (
    id integer NOT NULL,
    workspace_id integer,
    record_id integer NOT NULL,
    type character varying NOT NULL,
    actor character varying NOT NULL,
    actor_id character varying,
    data jsonb NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.events_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: events_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.events_id_seq OWNED BY public.events.id;


--
-- Name: human_touches; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.human_touches (
    id integer NOT NULL,
    workspace_id integer,
    kind character varying,
    actor character varying,
    at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    status character varying,
    detail jsonb
);


--
-- Name: human_touches_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.human_touches_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: human_touches_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.human_touches_id_seq OWNED BY public.human_touches.id;


--
-- Name: instance_state; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.instance_state (
    id integer NOT NULL,
    key character varying NOT NULL,
    value jsonb,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: instance_state_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.instance_state_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: instance_state_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.instance_state_id_seq OWNED BY public.instance_state.id;


--
-- Name: knowledge_chunks; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.knowledge_chunks (
    id integer NOT NULL,
    workspace_id integer,
    source character varying NOT NULL,
    layer public.enum_knowledge_chunks_layer NOT NULL,
    path character varying NOT NULL,
    logical character varying NOT NULL,
    product character varying,
    heading character varying,
    text character varying NOT NULL,
    commit character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: knowledge_chunks_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.knowledge_chunks_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: knowledge_chunks_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.knowledge_chunks_id_seq OWNED BY public.knowledge_chunks.id;


--
-- Name: memory_document_versions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.memory_document_versions (
    id integer NOT NULL,
    workspace_id integer,
    product_id integer,
    scope character varying NOT NULL,
    body character varying NOT NULL,
    author character varying NOT NULL,
    reason character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: memory_document_versions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.memory_document_versions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: memory_document_versions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.memory_document_versions_id_seq OWNED BY public.memory_document_versions.id;


--
-- Name: mirror_checks; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.mirror_checks (
    id integer NOT NULL,
    workspace_id integer,
    item_id integer NOT NULL,
    sha character varying NOT NULL,
    name character varying NOT NULL,
    status character varying,
    conclusion character varying,
    url character varying,
    forge_updated_at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: mirror_checks_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.mirror_checks_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: mirror_checks_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.mirror_checks_id_seq OWNED BY public.mirror_checks.id;


--
-- Name: mirror_comments; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.mirror_comments (
    id integer NOT NULL,
    workspace_id integer,
    item_id integer NOT NULL,
    forge_id character varying NOT NULL,
    author character varying,
    body character varying,
    forge_created_at timestamp(3) with time zone,
    forge_updated_at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: mirror_comments_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.mirror_comments_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: mirror_comments_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.mirror_comments_id_seq OWNED BY public.mirror_comments.id;


--
-- Name: mirror_items; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.mirror_items (
    id integer NOT NULL,
    workspace_id integer,
    source_id integer NOT NULL,
    product_id integer NOT NULL,
    repo character varying NOT NULL,
    number numeric NOT NULL,
    kind character varying NOT NULL,
    title character varying NOT NULL,
    body character varying,
    state character varying NOT NULL,
    author character varying,
    author_trusted boolean DEFAULT false,
    author_is_bot boolean DEFAULT false,
    labels jsonb,
    assignees jsonb,
    url character varying,
    forge_created_at timestamp(3) with time zone,
    forge_updated_at timestamp(3) with time zone,
    forge_closed_at timestamp(3) with time zone,
    head_sha character varying,
    head_ref character varying,
    closes jsonb,
    draft boolean DEFAULT false,
    synced_at timestamp(3) with time zone,
    gone_at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    merge_sha character varying,
    base_ref character varying,
    conflict_sha character varying,
    merge_check character varying
);


--
-- Name: mirror_items_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.mirror_items_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: mirror_items_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.mirror_items_id_seq OWNED BY public.mirror_items.id;


--
-- Name: payload_jobs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_jobs (
    id integer NOT NULL,
    input jsonb,
    completed_at timestamp(3) with time zone,
    total_tried numeric DEFAULT 0,
    has_error boolean DEFAULT false,
    error jsonb,
    task_slug public.enum_payload_jobs_task_slug,
    queue character varying DEFAULT 'default'::character varying,
    wait_until timestamp(3) with time zone,
    processing boolean DEFAULT false,
    concurrency_key character varying,
    meta jsonb,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: payload_jobs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_jobs_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_jobs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_jobs_id_seq OWNED BY public.payload_jobs.id;


--
-- Name: payload_jobs_log; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_jobs_log (
    _order integer NOT NULL,
    _parent_id integer NOT NULL,
    id character varying NOT NULL,
    executed_at timestamp(3) with time zone NOT NULL,
    completed_at timestamp(3) with time zone NOT NULL,
    task_slug public.enum_payload_jobs_log_task_slug NOT NULL,
    task_i_d character varying NOT NULL,
    input jsonb,
    output jsonb,
    state public.enum_payload_jobs_log_state NOT NULL,
    error jsonb
);


--
-- Name: payload_jobs_stats; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_jobs_stats (
    id integer NOT NULL,
    stats jsonb,
    updated_at timestamp(3) with time zone,
    created_at timestamp(3) with time zone
);


--
-- Name: payload_jobs_stats_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_jobs_stats_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_jobs_stats_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_jobs_stats_id_seq OWNED BY public.payload_jobs_stats.id;


--
-- Name: payload_kv; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_kv (
    id integer NOT NULL,
    key character varying NOT NULL,
    data jsonb NOT NULL
);


--
-- Name: payload_kv_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_kv_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_kv_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_kv_id_seq OWNED BY public.payload_kv.id;


--
-- Name: payload_locked_documents; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_locked_documents (
    id integer NOT NULL,
    global_slug character varying,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: payload_locked_documents_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_locked_documents_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_locked_documents_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_locked_documents_id_seq OWNED BY public.payload_locked_documents.id;


--
-- Name: payload_locked_documents_rels; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_locked_documents_rels (
    id integer NOT NULL,
    "order" integer,
    parent_id integer NOT NULL,
    path character varying NOT NULL,
    bauherren_id integer,
    workspaces_id integer,
    products_id integer,
    connections_id integer,
    repositories_id integer,
    ticket_sources_id integer,
    human_touches_id integer,
    knowledge_chunks_id integer,
    agent_keys_id integer,
    agent_sessions_id integer,
    instance_state_id integer,
    records_id integer,
    events_id integer,
    mirror_items_id integer,
    mirror_comments_id integer,
    mirror_checks_id integer,
    stage_runs_id integer,
    proofs_id integer,
    attachments_id integer,
    memory_document_versions_id integer,
    repo_instruction_files_id integer,
    retros_id integer,
    retro_messages_id integer,
    conversations_id integer,
    conversation_messages_id integer,
    conversation_files_id integer,
    ticket_relations_id integer,
    request_drafts_id integer,
    release_notes_id integer,
    product_releases_id integer,
    run_model_cost_id integer
);


--
-- Name: payload_locked_documents_rels_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_locked_documents_rels_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_locked_documents_rels_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_locked_documents_rels_id_seq OWNED BY public.payload_locked_documents_rels.id;


--
-- Name: payload_migrations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_migrations (
    id integer NOT NULL,
    name character varying,
    batch numeric,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: payload_migrations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_migrations_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_migrations_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_migrations_id_seq OWNED BY public.payload_migrations.id;


--
-- Name: payload_preferences; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_preferences (
    id integer NOT NULL,
    key character varying,
    value jsonb,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: payload_preferences_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_preferences_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_preferences_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_preferences_id_seq OWNED BY public.payload_preferences.id;


--
-- Name: payload_preferences_rels; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.payload_preferences_rels (
    id integer NOT NULL,
    "order" integer,
    parent_id integer NOT NULL,
    path character varying NOT NULL,
    bauherren_id integer
);


--
-- Name: payload_preferences_rels_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.payload_preferences_rels_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: payload_preferences_rels_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.payload_preferences_rels_id_seq OWNED BY public.payload_preferences_rels.id;


--
-- Name: product_releases; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.product_releases (
    id integer NOT NULL,
    workspace_id integer,
    product_id integer NOT NULL,
    version character varying NOT NULL,
    sha character varying NOT NULL,
    state character varying NOT NULL,
    steps jsonb NOT NULL,
    body character varying,
    tickets jsonb NOT NULL,
    forge_release character varying,
    failure character varying,
    claimed_at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: product_releases_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.product_releases_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: product_releases_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.product_releases_id_seq OWNED BY public.product_releases.id;


--
-- Name: products; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.products (
    id integer NOT NULL,
    workspace_id integer,
    name character varying NOT NULL,
    slug character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    staging_url character varying,
    deploy_checks character varying,
    path_sets jsonb DEFAULT '{}'::jsonb,
    state character varying DEFAULT 'observing'::character varying NOT NULL,
    connected_at timestamp(3) with time zone,
    risk_areas jsonb DEFAULT '[]'::jsonb,
    intake_excluded_labels jsonb DEFAULT '["bauherr:someday"]'::jsonb,
    outside_issues_per_day numeric DEFAULT 5,
    reporter_remind_days numeric DEFAULT 7,
    reporter_silent_days numeric DEFAULT 21,
    backlog_brief_limit numeric DEFAULT 5,
    required_checks character varying,
    auto_close boolean DEFAULT true,
    executor character varying DEFAULT 'session'::character varying,
    deploy_wait_minutes numeric DEFAULT 60,
    release_mode character varying DEFAULT 'factory'::character varying,
    auto_accept boolean DEFAULT false,
    auto_accept_max_send_back numeric DEFAULT 10,
    incident_intake boolean DEFAULT false,
    incident_secret character varying
);


--
-- Name: products_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.products_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: products_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.products_id_seq OWNED BY public.products.id;


--
-- Name: proofs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.proofs (
    id integer NOT NULL,
    workspace_id integer,
    record_id integer NOT NULL,
    criterion character varying NOT NULL,
    kind character varying NOT NULL,
    source character varying NOT NULL,
    sha character varying NOT NULL,
    body character varying,
    url character varying,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    attachment_id integer,
    exit_code numeric
);


--
-- Name: proofs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.proofs_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: proofs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.proofs_id_seq OWNED BY public.proofs.id;


--
-- Name: records; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.records (
    id integer NOT NULL,
    workspace_id integer,
    product_id integer NOT NULL,
    source_forge character varying NOT NULL,
    source_repo character varying NOT NULL,
    source_number numeric NOT NULL,
    stage character varying NOT NULL,
    waiting_on character varying NOT NULL,
    rank numeric DEFAULT 0 NOT NULL,
    version numeric DEFAULT 1 NOT NULL,
    data jsonb NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    status_comment_id character varying,
    status_comment_hash character varying,
    card jsonb,
    parked character varying,
    pr numeric
);


--
-- Name: records_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.records_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: records_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.records_id_seq OWNED BY public.records.id;


--
-- Name: release_notes; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.release_notes (
    id integer NOT NULL,
    workspace_id integer,
    product_id integer NOT NULL,
    version character varying NOT NULL,
    items jsonb NOT NULL,
    internal_count numeric DEFAULT 0 NOT NULL,
    generated_at timestamp(3) with time zone NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: release_notes_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.release_notes_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: release_notes_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.release_notes_id_seq OWNED BY public.release_notes.id;


--
-- Name: repo_instruction_files; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.repo_instruction_files (
    id integer NOT NULL,
    workspace_id integer,
    product_id integer NOT NULL,
    path character varying NOT NULL,
    lines numeric NOT NULL,
    chars numeric NOT NULL,
    commit character varying NOT NULL,
    synced_at timestamp(3) with time zone NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    repo character varying NOT NULL
);


--
-- Name: repo_instruction_files_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.repo_instruction_files_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: repo_instruction_files_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.repo_instruction_files_id_seq OWNED BY public.repo_instruction_files.id;


--
-- Name: repositories; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.repositories (
    id integer NOT NULL,
    workspace_id integer,
    full_name character varying NOT NULL,
    product_id integer NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: repositories_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.repositories_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: repositories_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.repositories_id_seq OWNED BY public.repositories.id;


--
-- Name: request_drafts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.request_drafts (
    id integer NOT NULL,
    workspace_id integer,
    conversation_id integer NOT NULL,
    product_id integer NOT NULL,
    state character varying NOT NULL,
    data jsonb NOT NULL,
    issue_number numeric,
    record_id integer,
    created_by character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: request_drafts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.request_drafts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: request_drafts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.request_drafts_id_seq OWNED BY public.request_drafts.id;


--
-- Name: retro_messages; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.retro_messages (
    id integer NOT NULL,
    workspace_id integer,
    retro_id integer NOT NULL,
    role character varying NOT NULL,
    body character varying NOT NULL,
    parts jsonb,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: retro_messages_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.retro_messages_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retro_messages_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.retro_messages_id_seq OWNED BY public.retro_messages.id;


--
-- Name: retros; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.retros (
    id integer NOT NULL,
    workspace_id integer,
    product_id integer NOT NULL,
    range_from timestamp(3) with time zone NOT NULL,
    range_to timestamp(3) with time zone NOT NULL,
    range_label character varying NOT NULL,
    state character varying NOT NULL,
    agreed jsonb NOT NULL,
    opening jsonb,
    outcome jsonb,
    created_by character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: retros_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.retros_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: retros_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.retros_id_seq OWNED BY public.retros.id;


--
-- Name: run_model_cost; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.run_model_cost (
    id integer NOT NULL,
    workspace_id integer,
    run_id integer NOT NULL,
    model character varying NOT NULL,
    connection character varying,
    day character varying NOT NULL,
    requests numeric DEFAULT 0 NOT NULL,
    failed numeric DEFAULT 0 NOT NULL,
    cost numeric,
    input_tokens numeric DEFAULT 0 NOT NULL,
    output_tokens numeric DEFAULT 0 NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: run_model_cost_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.run_model_cost_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: run_model_cost_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.run_model_cost_id_seq OWNED BY public.run_model_cost.id;


--
-- Name: stage_runs; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.stage_runs (
    id integer NOT NULL,
    workspace_id integer,
    record_id integer NOT NULL,
    stage character varying NOT NULL,
    role character varying NOT NULL,
    status character varying NOT NULL,
    fingerprint character varying NOT NULL,
    attempt numeric DEFAULT 0 NOT NULL,
    lease_token_hash character varying,
    leased_by character varying,
    lease_expires_at timestamp(3) with time zone,
    steps jsonb NOT NULL,
    result jsonb,
    error character varying,
    cost_usd numeric,
    started_at timestamp(3) with time zone,
    finished_at timestamp(3) with time zone,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    context jsonb,
    client_session character varying,
    input_tokens numeric,
    output_tokens numeric,
    cost_source character varying,
    cost_measured_at timestamp(3) with time zone,
    model character varying,
    criteria_checks jsonb
);


--
-- Name: stage_runs_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.stage_runs_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: stage_runs_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.stage_runs_id_seq OWNED BY public.stage_runs.id;


--
-- Name: ticket_relations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ticket_relations (
    id integer NOT NULL,
    workspace_id integer,
    from_item_id integer NOT NULL,
    to_item_id integer NOT NULL,
    type character varying NOT NULL,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL
);


--
-- Name: ticket_relations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ticket_relations_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ticket_relations_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ticket_relations_id_seq OWNED BY public.ticket_relations.id;


--
-- Name: ticket_sources; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.ticket_sources (
    id integer NOT NULL,
    workspace_id integer,
    repo character varying NOT NULL,
    product_id integer NOT NULL,
    connection_id integer NOT NULL,
    cursor character varying,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    last_polled_at timestamp(3) with time zone,
    last_error character varying,
    lookback_at timestamp(3) with time zone,
    reconciled_at timestamp(3) with time zone,
    imported_at timestamp(3) with time zone,
    default_branch character varying,
    branch_protected character varying,
    required_check_names jsonb,
    has_agents_file boolean,
    issue_form_count numeric,
    facts_at timestamp(3) with time zone,
    agents_file character varying,
    agents_file_cut boolean,
    release_facts jsonb,
    release_state jsonb
);


--
-- Name: ticket_sources_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.ticket_sources_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: ticket_sources_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.ticket_sources_id_seq OWNED BY public.ticket_sources.id;


--
-- Name: workspaces; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.workspaces (
    id integer NOT NULL,
    name character varying NOT NULL,
    slug character varying NOT NULL,
    gateway_key character varying,
    budget_usd30d numeric DEFAULT 50,
    model_by_tier jsonb DEFAULT '{"cheap": "claude-haiku-5-5", "strong": "claude-opus-5-5", "standard": "claude-sonnet-5-5"}'::jsonb,
    updated_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    created_at timestamp(3) with time zone DEFAULT now() NOT NULL,
    budget_unit public.enum_workspaces_budget_unit DEFAULT 'usd'::public.enum_workspaces_budget_unit,
    budget_tokens30d numeric DEFAULT 20000000,
    knowledge_connection_id integer,
    knowledge_repo character varying,
    knowledge_indexed jsonb,
    archived_at timestamp(3) with time zone,
    purge_at timestamp(3) with time zone
);


--
-- Name: workspaces_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.workspaces_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: workspaces_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.workspaces_id_seq OWNED BY public.workspaces.id;


--
-- Name: agent_keys id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_keys ALTER COLUMN id SET DEFAULT nextval('public.agent_keys_id_seq'::regclass);


--
-- Name: agent_sessions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_sessions ALTER COLUMN id SET DEFAULT nextval('public.agent_sessions_id_seq'::regclass);


--
-- Name: attachments id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.attachments ALTER COLUMN id SET DEFAULT nextval('public.attachments_id_seq'::regclass);


--
-- Name: bauherren id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren ALTER COLUMN id SET DEFAULT nextval('public.bauherren_id_seq'::regclass);


--
-- Name: bauherren_rels id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_rels ALTER COLUMN id SET DEFAULT nextval('public.bauherren_rels_id_seq'::regclass);


--
-- Name: connections id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.connections ALTER COLUMN id SET DEFAULT nextval('public.connections_id_seq'::regclass);


--
-- Name: conversation_files id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_files ALTER COLUMN id SET DEFAULT nextval('public.conversation_files_id_seq'::regclass);


--
-- Name: conversation_messages id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_messages ALTER COLUMN id SET DEFAULT nextval('public.conversation_messages_id_seq'::regclass);


--
-- Name: conversations id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversations ALTER COLUMN id SET DEFAULT nextval('public.conversations_id_seq'::regclass);


--
-- Name: events id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events ALTER COLUMN id SET DEFAULT nextval('public.events_id_seq'::regclass);


--
-- Name: human_touches id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.human_touches ALTER COLUMN id SET DEFAULT nextval('public.human_touches_id_seq'::regclass);


--
-- Name: instance_state id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.instance_state ALTER COLUMN id SET DEFAULT nextval('public.instance_state_id_seq'::regclass);


--
-- Name: knowledge_chunks id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.knowledge_chunks ALTER COLUMN id SET DEFAULT nextval('public.knowledge_chunks_id_seq'::regclass);


--
-- Name: memory_document_versions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memory_document_versions ALTER COLUMN id SET DEFAULT nextval('public.memory_document_versions_id_seq'::regclass);


--
-- Name: mirror_checks id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_checks ALTER COLUMN id SET DEFAULT nextval('public.mirror_checks_id_seq'::regclass);


--
-- Name: mirror_comments id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_comments ALTER COLUMN id SET DEFAULT nextval('public.mirror_comments_id_seq'::regclass);


--
-- Name: mirror_items id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_items ALTER COLUMN id SET DEFAULT nextval('public.mirror_items_id_seq'::regclass);


--
-- Name: payload_jobs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_jobs ALTER COLUMN id SET DEFAULT nextval('public.payload_jobs_id_seq'::regclass);


--
-- Name: payload_jobs_stats id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_jobs_stats ALTER COLUMN id SET DEFAULT nextval('public.payload_jobs_stats_id_seq'::regclass);


--
-- Name: payload_kv id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_kv ALTER COLUMN id SET DEFAULT nextval('public.payload_kv_id_seq'::regclass);


--
-- Name: payload_locked_documents id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents ALTER COLUMN id SET DEFAULT nextval('public.payload_locked_documents_id_seq'::regclass);


--
-- Name: payload_locked_documents_rels id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels ALTER COLUMN id SET DEFAULT nextval('public.payload_locked_documents_rels_id_seq'::regclass);


--
-- Name: payload_migrations id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_migrations ALTER COLUMN id SET DEFAULT nextval('public.payload_migrations_id_seq'::regclass);


--
-- Name: payload_preferences id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_preferences ALTER COLUMN id SET DEFAULT nextval('public.payload_preferences_id_seq'::regclass);


--
-- Name: payload_preferences_rels id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_preferences_rels ALTER COLUMN id SET DEFAULT nextval('public.payload_preferences_rels_id_seq'::regclass);


--
-- Name: product_releases id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.product_releases ALTER COLUMN id SET DEFAULT nextval('public.product_releases_id_seq'::regclass);


--
-- Name: products id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.products ALTER COLUMN id SET DEFAULT nextval('public.products_id_seq'::regclass);


--
-- Name: proofs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.proofs ALTER COLUMN id SET DEFAULT nextval('public.proofs_id_seq'::regclass);


--
-- Name: records id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.records ALTER COLUMN id SET DEFAULT nextval('public.records_id_seq'::regclass);


--
-- Name: release_notes id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.release_notes ALTER COLUMN id SET DEFAULT nextval('public.release_notes_id_seq'::regclass);


--
-- Name: repo_instruction_files id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repo_instruction_files ALTER COLUMN id SET DEFAULT nextval('public.repo_instruction_files_id_seq'::regclass);


--
-- Name: repositories id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repositories ALTER COLUMN id SET DEFAULT nextval('public.repositories_id_seq'::regclass);


--
-- Name: request_drafts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.request_drafts ALTER COLUMN id SET DEFAULT nextval('public.request_drafts_id_seq'::regclass);


--
-- Name: retro_messages id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retro_messages ALTER COLUMN id SET DEFAULT nextval('public.retro_messages_id_seq'::regclass);


--
-- Name: retros id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retros ALTER COLUMN id SET DEFAULT nextval('public.retros_id_seq'::regclass);


--
-- Name: run_model_cost id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.run_model_cost ALTER COLUMN id SET DEFAULT nextval('public.run_model_cost_id_seq'::regclass);


--
-- Name: stage_runs id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.stage_runs ALTER COLUMN id SET DEFAULT nextval('public.stage_runs_id_seq'::regclass);


--
-- Name: ticket_relations id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_relations ALTER COLUMN id SET DEFAULT nextval('public.ticket_relations_id_seq'::regclass);


--
-- Name: ticket_sources id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_sources ALTER COLUMN id SET DEFAULT nextval('public.ticket_sources_id_seq'::regclass);


--
-- Name: workspaces id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.workspaces ALTER COLUMN id SET DEFAULT nextval('public.workspaces_id_seq'::regclass);


--
-- Name: agent_keys agent_keys_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_keys
    ADD CONSTRAINT agent_keys_pkey PRIMARY KEY (id);


--
-- Name: agent_sessions agent_sessions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_sessions
    ADD CONSTRAINT agent_sessions_pkey PRIMARY KEY (id);


--
-- Name: attachments attachments_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.attachments
    ADD CONSTRAINT attachments_pkey PRIMARY KEY (id);


--
-- Name: bauherren_assignments bauherren_assignments_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_assignments
    ADD CONSTRAINT bauherren_assignments_pkey PRIMARY KEY (id);


--
-- Name: bauherren bauherren_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren
    ADD CONSTRAINT bauherren_pkey PRIMARY KEY (id);


--
-- Name: bauherren_rels bauherren_rels_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_rels
    ADD CONSTRAINT bauherren_rels_pkey PRIMARY KEY (id);


--
-- Name: bauherren_sessions bauherren_sessions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_sessions
    ADD CONSTRAINT bauherren_sessions_pkey PRIMARY KEY (id);


--
-- Name: bauherren_tenants bauherren_tenants_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_tenants
    ADD CONSTRAINT bauherren_tenants_pkey PRIMARY KEY (id);


--
-- Name: connections connections_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.connections
    ADD CONSTRAINT connections_pkey PRIMARY KEY (id);


--
-- Name: conversation_files conversation_files_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_files
    ADD CONSTRAINT conversation_files_pkey PRIMARY KEY (id);


--
-- Name: conversation_messages conversation_messages_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_messages
    ADD CONSTRAINT conversation_messages_pkey PRIMARY KEY (id);


--
-- Name: conversations conversations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversations
    ADD CONSTRAINT conversations_pkey PRIMARY KEY (id);


--
-- Name: events events_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_pkey PRIMARY KEY (id);


--
-- Name: human_touches human_touches_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.human_touches
    ADD CONSTRAINT human_touches_pkey PRIMARY KEY (id);


--
-- Name: instance_state instance_state_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.instance_state
    ADD CONSTRAINT instance_state_pkey PRIMARY KEY (id);


--
-- Name: knowledge_chunks knowledge_chunks_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.knowledge_chunks
    ADD CONSTRAINT knowledge_chunks_pkey PRIMARY KEY (id);


--
-- Name: memory_document_versions memory_document_versions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memory_document_versions
    ADD CONSTRAINT memory_document_versions_pkey PRIMARY KEY (id);


--
-- Name: mirror_checks mirror_checks_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_checks
    ADD CONSTRAINT mirror_checks_pkey PRIMARY KEY (id);


--
-- Name: mirror_comments mirror_comments_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_comments
    ADD CONSTRAINT mirror_comments_pkey PRIMARY KEY (id);


--
-- Name: mirror_items mirror_items_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_items
    ADD CONSTRAINT mirror_items_pkey PRIMARY KEY (id);


--
-- Name: payload_jobs_log payload_jobs_log_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_jobs_log
    ADD CONSTRAINT payload_jobs_log_pkey PRIMARY KEY (id);


--
-- Name: payload_jobs payload_jobs_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_jobs
    ADD CONSTRAINT payload_jobs_pkey PRIMARY KEY (id);


--
-- Name: payload_jobs_stats payload_jobs_stats_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_jobs_stats
    ADD CONSTRAINT payload_jobs_stats_pkey PRIMARY KEY (id);


--
-- Name: payload_kv payload_kv_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_kv
    ADD CONSTRAINT payload_kv_pkey PRIMARY KEY (id);


--
-- Name: payload_locked_documents payload_locked_documents_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents
    ADD CONSTRAINT payload_locked_documents_pkey PRIMARY KEY (id);


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_pkey PRIMARY KEY (id);


--
-- Name: payload_migrations payload_migrations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_migrations
    ADD CONSTRAINT payload_migrations_pkey PRIMARY KEY (id);


--
-- Name: payload_preferences payload_preferences_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_preferences
    ADD CONSTRAINT payload_preferences_pkey PRIMARY KEY (id);


--
-- Name: payload_preferences_rels payload_preferences_rels_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_preferences_rels
    ADD CONSTRAINT payload_preferences_rels_pkey PRIMARY KEY (id);


--
-- Name: product_releases product_releases_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.product_releases
    ADD CONSTRAINT product_releases_pkey PRIMARY KEY (id);


--
-- Name: products products_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.products
    ADD CONSTRAINT products_pkey PRIMARY KEY (id);


--
-- Name: proofs proofs_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.proofs
    ADD CONSTRAINT proofs_pkey PRIMARY KEY (id);


--
-- Name: records records_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.records
    ADD CONSTRAINT records_pkey PRIMARY KEY (id);


--
-- Name: release_notes release_notes_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.release_notes
    ADD CONSTRAINT release_notes_pkey PRIMARY KEY (id);


--
-- Name: repo_instruction_files repo_instruction_files_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repo_instruction_files
    ADD CONSTRAINT repo_instruction_files_pkey PRIMARY KEY (id);


--
-- Name: repositories repositories_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repositories
    ADD CONSTRAINT repositories_pkey PRIMARY KEY (id);


--
-- Name: request_drafts request_drafts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.request_drafts
    ADD CONSTRAINT request_drafts_pkey PRIMARY KEY (id);


--
-- Name: retro_messages retro_messages_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retro_messages
    ADD CONSTRAINT retro_messages_pkey PRIMARY KEY (id);


--
-- Name: retros retros_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retros
    ADD CONSTRAINT retros_pkey PRIMARY KEY (id);


--
-- Name: run_model_cost run_model_cost_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.run_model_cost
    ADD CONSTRAINT run_model_cost_pkey PRIMARY KEY (id);


--
-- Name: stage_runs stage_runs_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.stage_runs
    ADD CONSTRAINT stage_runs_pkey PRIMARY KEY (id);


--
-- Name: ticket_relations ticket_relations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_relations
    ADD CONSTRAINT ticket_relations_pkey PRIMARY KEY (id);


--
-- Name: ticket_sources ticket_sources_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_sources
    ADD CONSTRAINT ticket_sources_pkey PRIMARY KEY (id);


--
-- Name: workspaces workspaces_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.workspaces
    ADD CONSTRAINT workspaces_pkey PRIMARY KEY (id);


--
-- Name: agent_keys_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_keys_created_at_idx ON public.agent_keys USING btree (created_at);


--
-- Name: agent_keys_key_hash_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX agent_keys_key_hash_idx ON public.agent_keys USING btree (key_hash);


--
-- Name: agent_keys_owner_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_keys_owner_idx ON public.agent_keys USING btree (owner_id);


--
-- Name: agent_keys_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_keys_updated_at_idx ON public.agent_keys USING btree (updated_at);


--
-- Name: agent_keys_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_keys_workspace_idx ON public.agent_keys USING btree (workspace_id);


--
-- Name: agent_sessions_agent_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_sessions_agent_key_idx ON public.agent_sessions USING btree (agent_key_id);


--
-- Name: agent_sessions_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_sessions_created_at_idx ON public.agent_sessions USING btree (created_at);


--
-- Name: agent_sessions_owner_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_sessions_owner_idx ON public.agent_sessions USING btree (owner_id);


--
-- Name: agent_sessions_public_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX agent_sessions_public_id_idx ON public.agent_sessions USING btree (public_id);


--
-- Name: agent_sessions_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_sessions_updated_at_idx ON public.agent_sessions USING btree (updated_at);


--
-- Name: agent_sessions_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX agent_sessions_workspace_idx ON public.agent_sessions USING btree (workspace_id);


--
-- Name: attachments_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX attachments_created_at_idx ON public.attachments USING btree (created_at);


--
-- Name: attachments_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX attachments_record_idx ON public.attachments USING btree (record_id);


--
-- Name: attachments_run_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX attachments_run_idx ON public.attachments USING btree (run_id);


--
-- Name: attachments_token_hash_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX attachments_token_hash_idx ON public.attachments USING btree (token_hash);


--
-- Name: attachments_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX attachments_updated_at_idx ON public.attachments USING btree (updated_at);


--
-- Name: attachments_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX attachments_workspace_idx ON public.attachments USING btree (workspace_id);


--
-- Name: bauherren_assignments_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_assignments_order_idx ON public.bauherren_assignments USING btree (_order);


--
-- Name: bauherren_assignments_parent_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_assignments_parent_id_idx ON public.bauherren_assignments USING btree (_parent_id);


--
-- Name: bauherren_assignments_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_assignments_workspace_idx ON public.bauherren_assignments USING btree (workspace_id);


--
-- Name: bauherren_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_created_at_idx ON public.bauherren USING btree (created_at);


--
-- Name: bauherren_email_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX bauherren_email_idx ON public.bauherren USING btree (email);


--
-- Name: bauherren_oidc_subject_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_oidc_subject_idx ON public.bauherren USING btree (oidc_subject);


--
-- Name: bauherren_rels_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_rels_order_idx ON public.bauherren_rels USING btree ("order");


--
-- Name: bauherren_rels_parent_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_rels_parent_idx ON public.bauherren_rels USING btree (parent_id);


--
-- Name: bauherren_rels_path_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_rels_path_idx ON public.bauherren_rels USING btree (path);


--
-- Name: bauherren_rels_products_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_rels_products_id_idx ON public.bauherren_rels USING btree (products_id);


--
-- Name: bauherren_sessions_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_sessions_order_idx ON public.bauherren_sessions USING btree (_order);


--
-- Name: bauherren_sessions_parent_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_sessions_parent_id_idx ON public.bauherren_sessions USING btree (_parent_id);


--
-- Name: bauherren_tenants_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_tenants_order_idx ON public.bauherren_tenants USING btree (_order);


--
-- Name: bauherren_tenants_parent_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_tenants_parent_id_idx ON public.bauherren_tenants USING btree (_parent_id);


--
-- Name: bauherren_tenants_tenant_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_tenants_tenant_idx ON public.bauherren_tenants USING btree (tenant_id);


--
-- Name: bauherren_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX bauherren_updated_at_idx ON public.bauherren USING btree (updated_at);


--
-- Name: connections_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX connections_created_at_idx ON public.connections USING btree (created_at);


--
-- Name: connections_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX connections_updated_at_idx ON public.connections USING btree (updated_at);


--
-- Name: connections_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX connections_workspace_idx ON public.connections USING btree (workspace_id);


--
-- Name: conversation_files_conversation_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_files_conversation_idx ON public.conversation_files USING btree (conversation_id);


--
-- Name: conversation_files_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_files_created_at_idx ON public.conversation_files USING btree (created_at);


--
-- Name: conversation_files_message_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_files_message_idx ON public.conversation_files USING btree (message_id);


--
-- Name: conversation_files_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_files_updated_at_idx ON public.conversation_files USING btree (updated_at);


--
-- Name: conversation_files_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_files_workspace_idx ON public.conversation_files USING btree (workspace_id);


--
-- Name: conversation_messages_conversation_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_messages_conversation_idx ON public.conversation_messages USING btree (conversation_id);


--
-- Name: conversation_messages_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_messages_created_at_idx ON public.conversation_messages USING btree (created_at);


--
-- Name: conversation_messages_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_messages_updated_at_idx ON public.conversation_messages USING btree (updated_at);


--
-- Name: conversation_messages_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversation_messages_workspace_idx ON public.conversation_messages USING btree (workspace_id);


--
-- Name: conversations_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversations_created_at_idx ON public.conversations USING btree (created_at);


--
-- Name: conversations_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversations_record_idx ON public.conversations USING btree (record_id);


--
-- Name: conversations_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversations_updated_at_idx ON public.conversations USING btree (updated_at);


--
-- Name: conversations_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX conversations_workspace_idx ON public.conversations USING btree (workspace_id);


--
-- Name: events_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_created_at_idx ON public.events USING btree (created_at);


--
-- Name: events_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_record_idx ON public.events USING btree (record_id);


--
-- Name: events_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_updated_at_idx ON public.events USING btree (updated_at);


--
-- Name: events_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX events_workspace_idx ON public.events USING btree (workspace_id);


--
-- Name: fromItem_toItem_type_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX "fromItem_toItem_type_idx" ON public.ticket_relations USING btree (from_item_id, to_item_id, type);


--
-- Name: human_touches_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX human_touches_created_at_idx ON public.human_touches USING btree (created_at);


--
-- Name: human_touches_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX human_touches_updated_at_idx ON public.human_touches USING btree (updated_at);


--
-- Name: human_touches_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX human_touches_workspace_idx ON public.human_touches USING btree (workspace_id);


--
-- Name: instance_state_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX instance_state_created_at_idx ON public.instance_state USING btree (created_at);


--
-- Name: instance_state_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX instance_state_key_idx ON public.instance_state USING btree (key);


--
-- Name: instance_state_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX instance_state_updated_at_idx ON public.instance_state USING btree (updated_at);


--
-- Name: item_forgeId_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX "item_forgeId_idx" ON public.mirror_comments USING btree (item_id, forge_id);


--
-- Name: item_sha_name_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX item_sha_name_idx ON public.mirror_checks USING btree (item_id, sha, name);


--
-- Name: kind_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX kind_at_idx ON public.human_touches USING btree (kind, at);


--
-- Name: knowledge_chunks_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX knowledge_chunks_created_at_idx ON public.knowledge_chunks USING btree (created_at);


--
-- Name: knowledge_chunks_logical_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX knowledge_chunks_logical_idx ON public.knowledge_chunks USING btree (logical);


--
-- Name: knowledge_chunks_source_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX knowledge_chunks_source_idx ON public.knowledge_chunks USING btree (source);


--
-- Name: knowledge_chunks_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX knowledge_chunks_updated_at_idx ON public.knowledge_chunks USING btree (updated_at);


--
-- Name: knowledge_chunks_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX knowledge_chunks_workspace_idx ON public.knowledge_chunks USING btree (workspace_id);


--
-- Name: lastSeenAt_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "lastSeenAt_idx" ON public.agent_sessions USING btree (last_seen_at);


--
-- Name: memory_document_versions_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX memory_document_versions_created_at_idx ON public.memory_document_versions USING btree (created_at);


--
-- Name: memory_document_versions_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX memory_document_versions_product_idx ON public.memory_document_versions USING btree (product_id);


--
-- Name: memory_document_versions_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX memory_document_versions_updated_at_idx ON public.memory_document_versions USING btree (updated_at);


--
-- Name: memory_document_versions_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX memory_document_versions_workspace_idx ON public.memory_document_versions USING btree (workspace_id);


--
-- Name: mirror_checks_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_checks_created_at_idx ON public.mirror_checks USING btree (created_at);


--
-- Name: mirror_checks_item_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_checks_item_idx ON public.mirror_checks USING btree (item_id);


--
-- Name: mirror_checks_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_checks_updated_at_idx ON public.mirror_checks USING btree (updated_at);


--
-- Name: mirror_checks_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_checks_workspace_idx ON public.mirror_checks USING btree (workspace_id);


--
-- Name: mirror_comments_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_comments_created_at_idx ON public.mirror_comments USING btree (created_at);


--
-- Name: mirror_comments_item_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_comments_item_idx ON public.mirror_comments USING btree (item_id);


--
-- Name: mirror_comments_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_comments_updated_at_idx ON public.mirror_comments USING btree (updated_at);


--
-- Name: mirror_comments_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_comments_workspace_idx ON public.mirror_comments USING btree (workspace_id);


--
-- Name: mirror_items_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_items_created_at_idx ON public.mirror_items USING btree (created_at);


--
-- Name: mirror_items_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_items_product_idx ON public.mirror_items USING btree (product_id);


--
-- Name: mirror_items_source_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_items_source_idx ON public.mirror_items USING btree (source_id);


--
-- Name: mirror_items_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_items_updated_at_idx ON public.mirror_items USING btree (updated_at);


--
-- Name: mirror_items_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX mirror_items_workspace_idx ON public.mirror_items USING btree (workspace_id);


--
-- Name: payload_jobs_completed_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_completed_at_idx ON public.payload_jobs USING btree (completed_at);


--
-- Name: payload_jobs_concurrency_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_concurrency_key_idx ON public.payload_jobs USING btree (concurrency_key);


--
-- Name: payload_jobs_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_created_at_idx ON public.payload_jobs USING btree (created_at);


--
-- Name: payload_jobs_has_error_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_has_error_idx ON public.payload_jobs USING btree (has_error);


--
-- Name: payload_jobs_log_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_log_order_idx ON public.payload_jobs_log USING btree (_order);


--
-- Name: payload_jobs_log_parent_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_log_parent_id_idx ON public.payload_jobs_log USING btree (_parent_id);


--
-- Name: payload_jobs_processing_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_processing_idx ON public.payload_jobs USING btree (processing);


--
-- Name: payload_jobs_queue_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_queue_idx ON public.payload_jobs USING btree (queue);


--
-- Name: payload_jobs_task_slug_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_task_slug_idx ON public.payload_jobs USING btree (task_slug);


--
-- Name: payload_jobs_total_tried_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_total_tried_idx ON public.payload_jobs USING btree (total_tried);


--
-- Name: payload_jobs_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_updated_at_idx ON public.payload_jobs USING btree (updated_at);


--
-- Name: payload_jobs_wait_until_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_jobs_wait_until_idx ON public.payload_jobs USING btree (wait_until);


--
-- Name: payload_kv_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX payload_kv_key_idx ON public.payload_kv USING btree (key);


--
-- Name: payload_locked_documents_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_created_at_idx ON public.payload_locked_documents USING btree (created_at);


--
-- Name: payload_locked_documents_global_slug_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_global_slug_idx ON public.payload_locked_documents USING btree (global_slug);


--
-- Name: payload_locked_documents_rels_agent_keys_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_agent_keys_id_idx ON public.payload_locked_documents_rels USING btree (agent_keys_id);


--
-- Name: payload_locked_documents_rels_agent_sessions_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_agent_sessions_id_idx ON public.payload_locked_documents_rels USING btree (agent_sessions_id);


--
-- Name: payload_locked_documents_rels_attachments_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_attachments_id_idx ON public.payload_locked_documents_rels USING btree (attachments_id);


--
-- Name: payload_locked_documents_rels_bauherren_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_bauherren_id_idx ON public.payload_locked_documents_rels USING btree (bauherren_id);


--
-- Name: payload_locked_documents_rels_connections_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_connections_id_idx ON public.payload_locked_documents_rels USING btree (connections_id);


--
-- Name: payload_locked_documents_rels_conversation_files_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_conversation_files_id_idx ON public.payload_locked_documents_rels USING btree (conversation_files_id);


--
-- Name: payload_locked_documents_rels_conversation_messages_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_conversation_messages_id_idx ON public.payload_locked_documents_rels USING btree (conversation_messages_id);


--
-- Name: payload_locked_documents_rels_conversations_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_conversations_id_idx ON public.payload_locked_documents_rels USING btree (conversations_id);


--
-- Name: payload_locked_documents_rels_events_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_events_id_idx ON public.payload_locked_documents_rels USING btree (events_id);


--
-- Name: payload_locked_documents_rels_human_touches_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_human_touches_id_idx ON public.payload_locked_documents_rels USING btree (human_touches_id);


--
-- Name: payload_locked_documents_rels_instance_state_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_instance_state_id_idx ON public.payload_locked_documents_rels USING btree (instance_state_id);


--
-- Name: payload_locked_documents_rels_knowledge_chunks_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_knowledge_chunks_id_idx ON public.payload_locked_documents_rels USING btree (knowledge_chunks_id);


--
-- Name: payload_locked_documents_rels_memory_document_versions_i_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_memory_document_versions_i_idx ON public.payload_locked_documents_rels USING btree (memory_document_versions_id);


--
-- Name: payload_locked_documents_rels_mirror_checks_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_mirror_checks_id_idx ON public.payload_locked_documents_rels USING btree (mirror_checks_id);


--
-- Name: payload_locked_documents_rels_mirror_comments_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_mirror_comments_id_idx ON public.payload_locked_documents_rels USING btree (mirror_comments_id);


--
-- Name: payload_locked_documents_rels_mirror_items_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_mirror_items_id_idx ON public.payload_locked_documents_rels USING btree (mirror_items_id);


--
-- Name: payload_locked_documents_rels_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_order_idx ON public.payload_locked_documents_rels USING btree ("order");


--
-- Name: payload_locked_documents_rels_parent_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_parent_idx ON public.payload_locked_documents_rels USING btree (parent_id);


--
-- Name: payload_locked_documents_rels_path_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_path_idx ON public.payload_locked_documents_rels USING btree (path);


--
-- Name: payload_locked_documents_rels_product_releases_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_product_releases_id_idx ON public.payload_locked_documents_rels USING btree (product_releases_id);


--
-- Name: payload_locked_documents_rels_products_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_products_id_idx ON public.payload_locked_documents_rels USING btree (products_id);


--
-- Name: payload_locked_documents_rels_proofs_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_proofs_id_idx ON public.payload_locked_documents_rels USING btree (proofs_id);


--
-- Name: payload_locked_documents_rels_records_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_records_id_idx ON public.payload_locked_documents_rels USING btree (records_id);


--
-- Name: payload_locked_documents_rels_release_notes_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_release_notes_id_idx ON public.payload_locked_documents_rels USING btree (release_notes_id);


--
-- Name: payload_locked_documents_rels_repo_instruction_files_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_repo_instruction_files_id_idx ON public.payload_locked_documents_rels USING btree (repo_instruction_files_id);


--
-- Name: payload_locked_documents_rels_repositories_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_repositories_id_idx ON public.payload_locked_documents_rels USING btree (repositories_id);


--
-- Name: payload_locked_documents_rels_request_drafts_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_request_drafts_id_idx ON public.payload_locked_documents_rels USING btree (request_drafts_id);


--
-- Name: payload_locked_documents_rels_retro_messages_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_retro_messages_id_idx ON public.payload_locked_documents_rels USING btree (retro_messages_id);


--
-- Name: payload_locked_documents_rels_retros_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_retros_id_idx ON public.payload_locked_documents_rels USING btree (retros_id);


--
-- Name: payload_locked_documents_rels_run_model_cost_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_run_model_cost_id_idx ON public.payload_locked_documents_rels USING btree (run_model_cost_id);


--
-- Name: payload_locked_documents_rels_stage_runs_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_stage_runs_id_idx ON public.payload_locked_documents_rels USING btree (stage_runs_id);


--
-- Name: payload_locked_documents_rels_ticket_relations_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_ticket_relations_id_idx ON public.payload_locked_documents_rels USING btree (ticket_relations_id);


--
-- Name: payload_locked_documents_rels_ticket_sources_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_ticket_sources_id_idx ON public.payload_locked_documents_rels USING btree (ticket_sources_id);


--
-- Name: payload_locked_documents_rels_workspaces_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_rels_workspaces_id_idx ON public.payload_locked_documents_rels USING btree (workspaces_id);


--
-- Name: payload_locked_documents_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_locked_documents_updated_at_idx ON public.payload_locked_documents USING btree (updated_at);


--
-- Name: payload_migrations_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_migrations_created_at_idx ON public.payload_migrations USING btree (created_at);


--
-- Name: payload_migrations_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_migrations_updated_at_idx ON public.payload_migrations USING btree (updated_at);


--
-- Name: payload_preferences_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_created_at_idx ON public.payload_preferences USING btree (created_at);


--
-- Name: payload_preferences_key_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_key_idx ON public.payload_preferences USING btree (key);


--
-- Name: payload_preferences_rels_bauherren_id_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_rels_bauherren_id_idx ON public.payload_preferences_rels USING btree (bauherren_id);


--
-- Name: payload_preferences_rels_order_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_rels_order_idx ON public.payload_preferences_rels USING btree ("order");


--
-- Name: payload_preferences_rels_parent_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_rels_parent_idx ON public.payload_preferences_rels USING btree (parent_id);


--
-- Name: payload_preferences_rels_path_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_rels_path_idx ON public.payload_preferences_rels USING btree (path);


--
-- Name: payload_preferences_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX payload_preferences_updated_at_idx ON public.payload_preferences USING btree (updated_at);


--
-- Name: product_releases_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX product_releases_created_at_idx ON public.product_releases USING btree (created_at);


--
-- Name: product_releases_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX product_releases_product_idx ON public.product_releases USING btree (product_id);


--
-- Name: product_releases_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX product_releases_updated_at_idx ON public.product_releases USING btree (updated_at);


--
-- Name: product_releases_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX product_releases_workspace_idx ON public.product_releases USING btree (workspace_id);


--
-- Name: product_version_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX product_version_idx ON public.release_notes USING btree (product_id, version);


--
-- Name: products_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX products_created_at_idx ON public.products USING btree (created_at);


--
-- Name: products_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX products_updated_at_idx ON public.products USING btree (updated_at);


--
-- Name: products_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX products_workspace_idx ON public.products USING btree (workspace_id);


--
-- Name: proofs_attachment_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX proofs_attachment_idx ON public.proofs USING btree (attachment_id);


--
-- Name: proofs_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX proofs_created_at_idx ON public.proofs USING btree (created_at);


--
-- Name: proofs_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX proofs_record_idx ON public.proofs USING btree (record_id);


--
-- Name: proofs_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX proofs_updated_at_idx ON public.proofs USING btree (updated_at);


--
-- Name: proofs_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX proofs_workspace_idx ON public.proofs USING btree (workspace_id);


--
-- Name: records_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX records_created_at_idx ON public.records USING btree (created_at);


--
-- Name: records_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX records_product_idx ON public.records USING btree (product_id);


--
-- Name: records_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX records_updated_at_idx ON public.records USING btree (updated_at);


--
-- Name: records_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX records_workspace_idx ON public.records USING btree (workspace_id);


--
-- Name: release_notes_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX release_notes_created_at_idx ON public.release_notes USING btree (created_at);


--
-- Name: release_notes_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX release_notes_product_idx ON public.release_notes USING btree (product_id);


--
-- Name: release_notes_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX release_notes_updated_at_idx ON public.release_notes USING btree (updated_at);


--
-- Name: release_notes_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX release_notes_workspace_idx ON public.release_notes USING btree (workspace_id);


--
-- Name: repo_instruction_files_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repo_instruction_files_created_at_idx ON public.repo_instruction_files USING btree (created_at);


--
-- Name: repo_instruction_files_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repo_instruction_files_product_idx ON public.repo_instruction_files USING btree (product_id);


--
-- Name: repo_instruction_files_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repo_instruction_files_updated_at_idx ON public.repo_instruction_files USING btree (updated_at);


--
-- Name: repo_instruction_files_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repo_instruction_files_workspace_idx ON public.repo_instruction_files USING btree (workspace_id);


--
-- Name: repositories_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repositories_created_at_idx ON public.repositories USING btree (created_at);


--
-- Name: repositories_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repositories_product_idx ON public.repositories USING btree (product_id);


--
-- Name: repositories_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repositories_updated_at_idx ON public.repositories USING btree (updated_at);


--
-- Name: repositories_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX repositories_workspace_idx ON public.repositories USING btree (workspace_id);


--
-- Name: request_drafts_conversation_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX request_drafts_conversation_idx ON public.request_drafts USING btree (conversation_id);


--
-- Name: request_drafts_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX request_drafts_created_at_idx ON public.request_drafts USING btree (created_at);


--
-- Name: request_drafts_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX request_drafts_product_idx ON public.request_drafts USING btree (product_id);


--
-- Name: request_drafts_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX request_drafts_record_idx ON public.request_drafts USING btree (record_id);


--
-- Name: request_drafts_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX request_drafts_updated_at_idx ON public.request_drafts USING btree (updated_at);


--
-- Name: request_drafts_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX request_drafts_workspace_idx ON public.request_drafts USING btree (workspace_id);


--
-- Name: retro_messages_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retro_messages_created_at_idx ON public.retro_messages USING btree (created_at);


--
-- Name: retro_messages_retro_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retro_messages_retro_idx ON public.retro_messages USING btree (retro_id);


--
-- Name: retro_messages_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retro_messages_updated_at_idx ON public.retro_messages USING btree (updated_at);


--
-- Name: retro_messages_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retro_messages_workspace_idx ON public.retro_messages USING btree (workspace_id);


--
-- Name: retros_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retros_created_at_idx ON public.retros USING btree (created_at);


--
-- Name: retros_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retros_product_idx ON public.retros USING btree (product_id);


--
-- Name: retros_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retros_updated_at_idx ON public.retros USING btree (updated_at);


--
-- Name: retros_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX retros_workspace_idx ON public.retros USING btree (workspace_id);


--
-- Name: run_model_cost_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX run_model_cost_created_at_idx ON public.run_model_cost USING btree (created_at);


--
-- Name: run_model_cost_day_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX run_model_cost_day_idx ON public.run_model_cost USING btree (day);


--
-- Name: run_model_cost_run_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX run_model_cost_run_idx ON public.run_model_cost USING btree (run_id);


--
-- Name: run_model_cost_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX run_model_cost_updated_at_idx ON public.run_model_cost USING btree (updated_at);


--
-- Name: run_model_cost_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX run_model_cost_workspace_idx ON public.run_model_cost USING btree (workspace_id);


--
-- Name: stage_runs_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX stage_runs_created_at_idx ON public.stage_runs USING btree (created_at);


--
-- Name: stage_runs_one_live_per_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX stage_runs_one_live_per_record_idx ON public.stage_runs USING btree (record_id) WHERE ((status)::text = ANY ((ARRAY['queued'::character varying, 'claimed'::character varying])::text[]));


--
-- Name: stage_runs_record_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX stage_runs_record_idx ON public.stage_runs USING btree (record_id);


--
-- Name: stage_runs_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX stage_runs_updated_at_idx ON public.stage_runs USING btree (updated_at);


--
-- Name: stage_runs_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX stage_runs_workspace_idx ON public.stage_runs USING btree (workspace_id);


--
-- Name: ticket_relations_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_relations_created_at_idx ON public.ticket_relations USING btree (created_at);


--
-- Name: ticket_relations_from_item_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_relations_from_item_idx ON public.ticket_relations USING btree (from_item_id);


--
-- Name: ticket_relations_to_item_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_relations_to_item_idx ON public.ticket_relations USING btree (to_item_id);


--
-- Name: ticket_relations_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_relations_updated_at_idx ON public.ticket_relations USING btree (updated_at);


--
-- Name: ticket_relations_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_relations_workspace_idx ON public.ticket_relations USING btree (workspace_id);


--
-- Name: ticket_sources_connection_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_sources_connection_idx ON public.ticket_sources USING btree (connection_id);


--
-- Name: ticket_sources_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_sources_created_at_idx ON public.ticket_sources USING btree (created_at);


--
-- Name: ticket_sources_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_sources_product_idx ON public.ticket_sources USING btree (product_id);


--
-- Name: ticket_sources_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_sources_updated_at_idx ON public.ticket_sources USING btree (updated_at);


--
-- Name: ticket_sources_workspace_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ticket_sources_workspace_idx ON public.ticket_sources USING btree (workspace_id);


--
-- Name: version_product_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX version_product_idx ON public.product_releases USING btree (version, product_id);


--
-- Name: workspace_disconnectedAt_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX "workspace_disconnectedAt_idx" ON public.agent_sessions USING btree (workspace_id, disconnected_at);


--
-- Name: workspace_owner_clientKey_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX "workspace_owner_clientKey_idx" ON public.agent_sessions USING btree (workspace_id, owner_id, client_key);


--
-- Name: workspace_product_repo_path_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX workspace_product_repo_path_idx ON public.repo_instruction_files USING btree (workspace_id, product_id, repo, path);


--
-- Name: workspace_repo_number_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX workspace_repo_number_idx ON public.mirror_items USING btree (workspace_id, repo, number);


--
-- Name: workspace_slug_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX workspace_slug_idx ON public.connections USING btree (workspace_id, slug);


--
-- Name: workspace_sourceForge_sourceRepo_sourceNumber_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX "workspace_sourceForge_sourceRepo_sourceNumber_idx" ON public.records USING btree (workspace_id, source_forge, source_repo, source_number);


--
-- Name: workspaces_created_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX workspaces_created_at_idx ON public.workspaces USING btree (created_at);


--
-- Name: workspaces_knowledge_connection_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX workspaces_knowledge_connection_idx ON public.workspaces USING btree (knowledge_connection_id);


--
-- Name: workspaces_slug_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX workspaces_slug_idx ON public.workspaces USING btree (slug);


--
-- Name: workspaces_updated_at_idx; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX workspaces_updated_at_idx ON public.workspaces USING btree (updated_at);


--
-- Name: agent_keys agent_keys_owner_id_bauherren_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_keys
    ADD CONSTRAINT agent_keys_owner_id_bauherren_id_fk FOREIGN KEY (owner_id) REFERENCES public.bauherren(id) ON DELETE SET NULL;


--
-- Name: agent_keys agent_keys_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_keys
    ADD CONSTRAINT agent_keys_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: agent_sessions agent_sessions_agent_key_id_agent_keys_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_sessions
    ADD CONSTRAINT agent_sessions_agent_key_id_agent_keys_id_fk FOREIGN KEY (agent_key_id) REFERENCES public.agent_keys(id) ON DELETE SET NULL;


--
-- Name: agent_sessions agent_sessions_owner_id_bauherren_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_sessions
    ADD CONSTRAINT agent_sessions_owner_id_bauherren_id_fk FOREIGN KEY (owner_id) REFERENCES public.bauherren(id) ON DELETE SET NULL;


--
-- Name: agent_sessions agent_sessions_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.agent_sessions
    ADD CONSTRAINT agent_sessions_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: attachments attachments_record_id_records_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.attachments
    ADD CONSTRAINT attachments_record_id_records_id_fk FOREIGN KEY (record_id) REFERENCES public.records(id) ON DELETE SET NULL;


--
-- Name: attachments attachments_run_id_stage_runs_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.attachments
    ADD CONSTRAINT attachments_run_id_stage_runs_id_fk FOREIGN KEY (run_id) REFERENCES public.stage_runs(id) ON DELETE SET NULL;


--
-- Name: attachments attachments_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.attachments
    ADD CONSTRAINT attachments_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: bauherren_assignments bauherren_assignments_parent_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_assignments
    ADD CONSTRAINT bauherren_assignments_parent_id_fk FOREIGN KEY (_parent_id) REFERENCES public.bauherren(id) ON DELETE CASCADE;


--
-- Name: bauherren_assignments bauherren_assignments_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_assignments
    ADD CONSTRAINT bauherren_assignments_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: bauherren_rels bauherren_rels_parent_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_rels
    ADD CONSTRAINT bauherren_rels_parent_fk FOREIGN KEY (parent_id) REFERENCES public.bauherren(id) ON DELETE CASCADE;


--
-- Name: bauherren_rels bauherren_rels_products_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_rels
    ADD CONSTRAINT bauherren_rels_products_fk FOREIGN KEY (products_id) REFERENCES public.products(id) ON DELETE CASCADE;


--
-- Name: bauherren_sessions bauherren_sessions_parent_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_sessions
    ADD CONSTRAINT bauherren_sessions_parent_id_fk FOREIGN KEY (_parent_id) REFERENCES public.bauherren(id) ON DELETE CASCADE;


--
-- Name: bauherren_tenants bauherren_tenants_parent_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_tenants
    ADD CONSTRAINT bauherren_tenants_parent_id_fk FOREIGN KEY (_parent_id) REFERENCES public.bauherren(id) ON DELETE CASCADE;


--
-- Name: bauherren_tenants bauherren_tenants_tenant_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.bauherren_tenants
    ADD CONSTRAINT bauherren_tenants_tenant_id_workspaces_id_fk FOREIGN KEY (tenant_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: connections connections_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.connections
    ADD CONSTRAINT connections_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: conversation_files conversation_files_conversation_id_conversations_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_files
    ADD CONSTRAINT conversation_files_conversation_id_conversations_id_fk FOREIGN KEY (conversation_id) REFERENCES public.conversations(id) ON DELETE SET NULL;


--
-- Name: conversation_files conversation_files_message_id_conversation_messages_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_files
    ADD CONSTRAINT conversation_files_message_id_conversation_messages_id_fk FOREIGN KEY (message_id) REFERENCES public.conversation_messages(id) ON DELETE SET NULL;


--
-- Name: conversation_files conversation_files_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_files
    ADD CONSTRAINT conversation_files_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: conversation_messages conversation_messages_conversation_id_conversations_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_messages
    ADD CONSTRAINT conversation_messages_conversation_id_conversations_id_fk FOREIGN KEY (conversation_id) REFERENCES public.conversations(id) ON DELETE SET NULL;


--
-- Name: conversation_messages conversation_messages_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversation_messages
    ADD CONSTRAINT conversation_messages_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: conversations conversations_record_id_records_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversations
    ADD CONSTRAINT conversations_record_id_records_id_fk FOREIGN KEY (record_id) REFERENCES public.records(id) ON DELETE SET NULL;


--
-- Name: conversations conversations_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.conversations
    ADD CONSTRAINT conversations_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: events events_record_id_records_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_record_id_records_id_fk FOREIGN KEY (record_id) REFERENCES public.records(id) ON DELETE SET NULL;


--
-- Name: events events_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: human_touches human_touches_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.human_touches
    ADD CONSTRAINT human_touches_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: knowledge_chunks knowledge_chunks_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.knowledge_chunks
    ADD CONSTRAINT knowledge_chunks_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: memory_document_versions memory_document_versions_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memory_document_versions
    ADD CONSTRAINT memory_document_versions_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: memory_document_versions memory_document_versions_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.memory_document_versions
    ADD CONSTRAINT memory_document_versions_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: mirror_checks mirror_checks_item_id_mirror_items_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_checks
    ADD CONSTRAINT mirror_checks_item_id_mirror_items_id_fk FOREIGN KEY (item_id) REFERENCES public.mirror_items(id) ON DELETE SET NULL;


--
-- Name: mirror_checks mirror_checks_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_checks
    ADD CONSTRAINT mirror_checks_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: mirror_comments mirror_comments_item_id_mirror_items_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_comments
    ADD CONSTRAINT mirror_comments_item_id_mirror_items_id_fk FOREIGN KEY (item_id) REFERENCES public.mirror_items(id) ON DELETE SET NULL;


--
-- Name: mirror_comments mirror_comments_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_comments
    ADD CONSTRAINT mirror_comments_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: mirror_items mirror_items_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_items
    ADD CONSTRAINT mirror_items_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: mirror_items mirror_items_source_id_ticket_sources_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_items
    ADD CONSTRAINT mirror_items_source_id_ticket_sources_id_fk FOREIGN KEY (source_id) REFERENCES public.ticket_sources(id) ON DELETE SET NULL;


--
-- Name: mirror_items mirror_items_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.mirror_items
    ADD CONSTRAINT mirror_items_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: payload_jobs_log payload_jobs_log_parent_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_jobs_log
    ADD CONSTRAINT payload_jobs_log_parent_id_fk FOREIGN KEY (_parent_id) REFERENCES public.payload_jobs(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_agent_keys_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_agent_keys_fk FOREIGN KEY (agent_keys_id) REFERENCES public.agent_keys(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_agent_sessions_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_agent_sessions_fk FOREIGN KEY (agent_sessions_id) REFERENCES public.agent_sessions(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_attachments_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_attachments_fk FOREIGN KEY (attachments_id) REFERENCES public.attachments(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_bauherren_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_bauherren_fk FOREIGN KEY (bauherren_id) REFERENCES public.bauherren(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_connections_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_connections_fk FOREIGN KEY (connections_id) REFERENCES public.connections(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_conversation_files_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_conversation_files_fk FOREIGN KEY (conversation_files_id) REFERENCES public.conversation_files(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_conversation_messages_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_conversation_messages_fk FOREIGN KEY (conversation_messages_id) REFERENCES public.conversation_messages(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_conversations_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_conversations_fk FOREIGN KEY (conversations_id) REFERENCES public.conversations(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_events_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_events_fk FOREIGN KEY (events_id) REFERENCES public.events(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_human_touches_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_human_touches_fk FOREIGN KEY (human_touches_id) REFERENCES public.human_touches(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_instance_state_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_instance_state_fk FOREIGN KEY (instance_state_id) REFERENCES public.instance_state(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_knowledge_chunks_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_knowledge_chunks_fk FOREIGN KEY (knowledge_chunks_id) REFERENCES public.knowledge_chunks(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_memory_document_versions_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_memory_document_versions_fk FOREIGN KEY (memory_document_versions_id) REFERENCES public.memory_document_versions(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_mirror_checks_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_mirror_checks_fk FOREIGN KEY (mirror_checks_id) REFERENCES public.mirror_checks(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_mirror_comments_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_mirror_comments_fk FOREIGN KEY (mirror_comments_id) REFERENCES public.mirror_comments(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_mirror_items_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_mirror_items_fk FOREIGN KEY (mirror_items_id) REFERENCES public.mirror_items(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_parent_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_parent_fk FOREIGN KEY (parent_id) REFERENCES public.payload_locked_documents(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_product_releases_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_product_releases_fk FOREIGN KEY (product_releases_id) REFERENCES public.product_releases(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_products_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_products_fk FOREIGN KEY (products_id) REFERENCES public.products(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_proofs_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_proofs_fk FOREIGN KEY (proofs_id) REFERENCES public.proofs(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_records_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_records_fk FOREIGN KEY (records_id) REFERENCES public.records(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_release_notes_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_release_notes_fk FOREIGN KEY (release_notes_id) REFERENCES public.release_notes(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_repo_instruction_files_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_repo_instruction_files_fk FOREIGN KEY (repo_instruction_files_id) REFERENCES public.repo_instruction_files(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_repositories_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_repositories_fk FOREIGN KEY (repositories_id) REFERENCES public.repositories(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_request_drafts_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_request_drafts_fk FOREIGN KEY (request_drafts_id) REFERENCES public.request_drafts(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_retro_messages_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_retro_messages_fk FOREIGN KEY (retro_messages_id) REFERENCES public.retro_messages(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_retros_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_retros_fk FOREIGN KEY (retros_id) REFERENCES public.retros(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_run_model_cost_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_run_model_cost_fk FOREIGN KEY (run_model_cost_id) REFERENCES public.run_model_cost(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_stage_runs_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_stage_runs_fk FOREIGN KEY (stage_runs_id) REFERENCES public.stage_runs(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_ticket_relations_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_ticket_relations_fk FOREIGN KEY (ticket_relations_id) REFERENCES public.ticket_relations(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_ticket_sources_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_ticket_sources_fk FOREIGN KEY (ticket_sources_id) REFERENCES public.ticket_sources(id) ON DELETE CASCADE;


--
-- Name: payload_locked_documents_rels payload_locked_documents_rels_workspaces_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_locked_documents_rels
    ADD CONSTRAINT payload_locked_documents_rels_workspaces_fk FOREIGN KEY (workspaces_id) REFERENCES public.workspaces(id) ON DELETE CASCADE;


--
-- Name: payload_preferences_rels payload_preferences_rels_bauherren_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_preferences_rels
    ADD CONSTRAINT payload_preferences_rels_bauherren_fk FOREIGN KEY (bauherren_id) REFERENCES public.bauherren(id) ON DELETE CASCADE;


--
-- Name: payload_preferences_rels payload_preferences_rels_parent_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.payload_preferences_rels
    ADD CONSTRAINT payload_preferences_rels_parent_fk FOREIGN KEY (parent_id) REFERENCES public.payload_preferences(id) ON DELETE CASCADE;


--
-- Name: product_releases product_releases_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.product_releases
    ADD CONSTRAINT product_releases_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: product_releases product_releases_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.product_releases
    ADD CONSTRAINT product_releases_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: products products_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.products
    ADD CONSTRAINT products_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: proofs proofs_attachment_id_attachments_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.proofs
    ADD CONSTRAINT proofs_attachment_id_attachments_id_fk FOREIGN KEY (attachment_id) REFERENCES public.attachments(id) ON DELETE SET NULL;


--
-- Name: proofs proofs_record_id_records_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.proofs
    ADD CONSTRAINT proofs_record_id_records_id_fk FOREIGN KEY (record_id) REFERENCES public.records(id) ON DELETE SET NULL;


--
-- Name: proofs proofs_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.proofs
    ADD CONSTRAINT proofs_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: records records_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.records
    ADD CONSTRAINT records_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: records records_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.records
    ADD CONSTRAINT records_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: release_notes release_notes_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.release_notes
    ADD CONSTRAINT release_notes_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: release_notes release_notes_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.release_notes
    ADD CONSTRAINT release_notes_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: repo_instruction_files repo_instruction_files_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repo_instruction_files
    ADD CONSTRAINT repo_instruction_files_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: repo_instruction_files repo_instruction_files_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repo_instruction_files
    ADD CONSTRAINT repo_instruction_files_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: repositories repositories_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repositories
    ADD CONSTRAINT repositories_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: repositories repositories_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.repositories
    ADD CONSTRAINT repositories_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: request_drafts request_drafts_conversation_id_conversations_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.request_drafts
    ADD CONSTRAINT request_drafts_conversation_id_conversations_id_fk FOREIGN KEY (conversation_id) REFERENCES public.conversations(id) ON DELETE SET NULL;


--
-- Name: request_drafts request_drafts_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.request_drafts
    ADD CONSTRAINT request_drafts_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: request_drafts request_drafts_record_id_records_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.request_drafts
    ADD CONSTRAINT request_drafts_record_id_records_id_fk FOREIGN KEY (record_id) REFERENCES public.records(id) ON DELETE SET NULL;


--
-- Name: request_drafts request_drafts_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.request_drafts
    ADD CONSTRAINT request_drafts_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: retro_messages retro_messages_retro_id_retros_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retro_messages
    ADD CONSTRAINT retro_messages_retro_id_retros_id_fk FOREIGN KEY (retro_id) REFERENCES public.retros(id) ON DELETE SET NULL;


--
-- Name: retro_messages retro_messages_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retro_messages
    ADD CONSTRAINT retro_messages_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: retros retros_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retros
    ADD CONSTRAINT retros_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: retros retros_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.retros
    ADD CONSTRAINT retros_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: run_model_cost run_model_cost_run_id_stage_runs_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.run_model_cost
    ADD CONSTRAINT run_model_cost_run_id_stage_runs_id_fk FOREIGN KEY (run_id) REFERENCES public.stage_runs(id) ON DELETE SET NULL;


--
-- Name: run_model_cost run_model_cost_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.run_model_cost
    ADD CONSTRAINT run_model_cost_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: stage_runs stage_runs_record_id_records_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.stage_runs
    ADD CONSTRAINT stage_runs_record_id_records_id_fk FOREIGN KEY (record_id) REFERENCES public.records(id) ON DELETE SET NULL;


--
-- Name: stage_runs stage_runs_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.stage_runs
    ADD CONSTRAINT stage_runs_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: ticket_relations ticket_relations_from_item_id_mirror_items_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_relations
    ADD CONSTRAINT ticket_relations_from_item_id_mirror_items_id_fk FOREIGN KEY (from_item_id) REFERENCES public.mirror_items(id) ON DELETE SET NULL;


--
-- Name: ticket_relations ticket_relations_to_item_id_mirror_items_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_relations
    ADD CONSTRAINT ticket_relations_to_item_id_mirror_items_id_fk FOREIGN KEY (to_item_id) REFERENCES public.mirror_items(id) ON DELETE SET NULL;


--
-- Name: ticket_relations ticket_relations_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_relations
    ADD CONSTRAINT ticket_relations_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: ticket_sources ticket_sources_connection_id_connections_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_sources
    ADD CONSTRAINT ticket_sources_connection_id_connections_id_fk FOREIGN KEY (connection_id) REFERENCES public.connections(id) ON DELETE SET NULL;


--
-- Name: ticket_sources ticket_sources_product_id_products_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_sources
    ADD CONSTRAINT ticket_sources_product_id_products_id_fk FOREIGN KEY (product_id) REFERENCES public.products(id) ON DELETE SET NULL;


--
-- Name: ticket_sources ticket_sources_workspace_id_workspaces_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.ticket_sources
    ADD CONSTRAINT ticket_sources_workspace_id_workspaces_id_fk FOREIGN KEY (workspace_id) REFERENCES public.workspaces(id) ON DELETE SET NULL;


--
-- Name: workspaces workspaces_knowledge_connection_id_connections_id_fk; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.workspaces
    ADD CONSTRAINT workspaces_knowledge_connection_id_connections_id_fk FOREIGN KEY (knowledge_connection_id) REFERENCES public.connections(id) ON DELETE SET NULL;


--
-- PostgreSQL database dump complete
--

\unrestrict JJPIhk0ZeOSHvSCdjdzZVdAafwAW9dpIsqAZApXJbwe5lMdxV1lVnNaqvp1YdCt

