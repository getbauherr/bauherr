import { type Reach, type Warning } from '../instruction-files'

export type InstructionFileRow = { repo: string; path: string; lines: number; reach: Reach; warnings: Warning[] }

export type InstructionFilesView = { read: boolean; multiRepo: boolean; files: InstructionFileRow[] }
