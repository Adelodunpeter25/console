import type { ProjectInfo } from "../../gen/console/v1/project_pb";

export type Project = {
	id: string;
	name: string;
	path: string;
	createdAt: number;
	updatedAt: number;
	/** The same repository has the same key on every server; empty from an older one. */
	projectKey: string;
	branch: string;
};

export const projectFrom = (project: ProjectInfo): Project => ({
	id: project.id,
	name: project.name,
	path: project.path,
	createdAt: Number(project.createdAt),
	updatedAt: Number(project.updatedAt),
	projectKey: project.projectKey,
	branch: project.branch,
});
