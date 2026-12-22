export interface ProjectSummary {
	project_path: string;
	session_count?: number;
	request_count?: number;
	first_seen: string;
	last_seen: string;
	pinned: boolean;
	custom_name: string | null;
	project_id?: number | null;
	project_uuid?: string;
}

export interface ProjectWithCounts extends ProjectSummary {
	session_count: number;
	request_count: number;
}

export interface ProjectErrorBody {
	error: string;
	message: string;
}
