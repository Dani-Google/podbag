terraform {
  required_version = ">= 1.10.0, < 2.0.0"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "= 5.0.0"
    }
  }
}

variable "account_id" {
  type        = string
  description = "AWS account approved for this deployment root."
  validation {
    condition     = can(regex("^[0-9]{12}$", var.account_id))
    error_message = "Supply the expected 12-digit AWS account ID."
  }
}

provider "aws" {
  region              = "ap-northeast-2"
  allowed_account_ids = [var.account_id]
  default_tags {
    tags = {
      Project     = "podbag-terraform-mirror"
      Environment = "prod"
      ManagedBy   = "Terraform"
    }
  }
}
